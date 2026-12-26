use std::sync::{Arc, LazyLock};

use cssparser::{Parser, Token};

use crate::atom::Atoms;
use crate::hash::FastMap;
use crate::limits;
use crate::properties::ParseMode;
use crate::stylesheets::{Descriptors, OtherKind, Rule, Stylesheet};
use crate::tree::NodeId;
use crate::values::list::{ListStyleType, SymbolsKind};
use crate::values::number::IntegerOrCalc;
use crate::values::{Context, PResult, Parse, invalid};

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct CounterText {
    pub prefix: String,
    pub text: String,
    pub suffix: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum System {
    Cyclic,
    Numeric,
    Alphabetic,
    Symbolic,
    Additive,
    Fixed(i32),
    EastAsian { digits: [char; 10], marks: [char; 5], ones: Ones, groups: Groups },
    Ethiopic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ones {
    Kept,
    NotInTeens,
    OnlyAlone,
    NotBeforeTenThousand,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Groups {
    Zeroed,
    Joined,
    Spaced,
}

type Ranges = Vec<(i64, i64)>;

#[derive(Clone, Debug, PartialEq, Default)]
struct Parts {
    symbols: Option<Vec<Box<str>>>,
    additive: Option<Vec<(i32, Box<str>)>>,
    negative: Option<(Box<str>, Box<str>)>,
    prefix: Option<Box<str>>,
    suffix: Option<Box<str>>,
    range: Option<Option<Ranges>>,
    pad: Option<(usize, Box<str>)>,
    fallback: Option<Box<str>>,
}

#[derive(Clone, Debug, PartialEq)]
enum Base {
    System(System),
    Extends(Box<str>),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CounterRule {
    base: Base,
    parts: Parts,
}

type TreeScope = Option<NodeId>;

pub(crate) type CounterRules = FastMap<(TreeScope, Box<str>), Arc<CounterRule>>;

#[derive(Debug)]
struct Resolved {
    system: System,
    symbols: Vec<Box<str>>,
    additive: Vec<(i32, Box<str>)>,
    negative: (Box<str>, Box<str>),
    prefix: Box<str>,
    suffix: Box<str>,
    range: Option<Ranges>,
    pad: (usize, Box<str>),
    fallback: Option<(Box<str>, usize)>,
}

#[derive(Default)]
pub(crate) struct CounterStyles {
    rules: CounterRules,
    resolved: FastMap<(TreeScope, Box<str>), Option<Arc<Resolved>>>,
    version: u64,
}

impl System {
    fn signs(self) -> bool {
        !matches!(self, System::Cyclic | System::Fixed(_) | System::Ethiopic)
    }

    fn holds(self, value: i64) -> bool {
        match self {
            System::Cyclic | System::Numeric | System::Fixed(_) | System::EastAsian { .. } => true,
            System::Alphabetic | System::Symbolic | System::Ethiopic => value >= 1,
            System::Additive => value >= 0,
        }
    }
}

fn all<T>(text: &str, parse: impl FnOnce(&mut Parser) -> PResult<T>) -> Option<T> {
    let mut parser = Parser::new(text);
    parser.set_nested_block_limit(limits::PARSE_NESTING);
    parser.parse_entirely(parse).ok()
}

fn symbol(input: &mut Parser) -> PResult<Box<str>> {
    let token = input.next()?.clone();
    match token {
        Token::QuotedString(text) => Ok(text.as_ref().into()),
        Token::Ident(name) => Ok(name.as_ref().into()),
        Token::UnquotedUrl(_) => Ok("".into()),
        Token::Function(_) => {
            input.parse_nested_block(|i| {
                while i.next().is_ok() {}
                Ok::<_, cssparser::ParseError<()>>(())
            })?;
            Ok("".into())
        }
        _ => invalid(),
    }
}

fn symbols(input: &mut Parser) -> PResult<Vec<Box<str>>> {
    let mut out = vec![symbol(input)?];
    while let Ok(next) = input.try_parse(symbol) {
        if out.len() >= limits::LIST_SYMBOLS {
            return invalid();
        }
        out.push(next);
    }
    Ok(out)
}

fn integer(input: &mut Parser, cx: &Context) -> PResult<i32> {
    Ok(IntegerOrCalc::parse(input)?.compute(cx))
}

fn weighted(input: &mut Parser, cx: &Context) -> PResult<(i32, Box<str>)> {
    let weight = integer(input, cx)?;
    Ok((weight.max(0), symbol(input)?))
}

fn bound(input: &mut Parser, cx: &Context, infinite: i64) -> PResult<i64> {
    if input.try_parse(|i| i.expect_ident_matching("infinite")).is_ok() {
        return Ok(infinite);
    }
    integer(input, cx).map(i64::from)
}

fn range(input: &mut Parser, cx: &Context) -> PResult<Option<Ranges>> {
    if input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
        return Ok(None);
    }
    input.parse_comma_separated(|i| Ok((bound(i, cx, i64::MIN)?, bound(i, cx, i64::MAX)?))).map(Some)
}

fn base(input: &mut Parser, cx: &Context) -> PResult<Base> {
    let word = input.expect_ident()?.to_ascii_lowercase();
    Ok(Base::System(match word.as_str() {
        "cyclic" => System::Cyclic,
        "numeric" => System::Numeric,
        "alphabetic" => System::Alphabetic,
        "symbolic" => System::Symbolic,
        "additive" => System::Additive,
        "fixed" => System::Fixed(input.try_parse(|i| integer(i, cx)).unwrap_or(1)),
        "extends" => return Ok(Base::Extends(style_name(input.expect_ident()?))),
        _ => return invalid(),
    }))
}

pub(crate) fn style_name(name: &str) -> Box<str> {
    crate::values::list::counter_style_name(name).unwrap_or_else(|| name.into())
}

impl CounterRule {
    pub(crate) fn of(descriptors: &Descriptors, cx: &Context) -> Option<CounterRule> {
        let text = |name: &str| descriptors.get(name).map(|d| &*d.value);
        let base = match text("system") {
            Some(value) => all(value, |i| base(i, cx))?,
            None => Base::System(System::Symbolic),
        };
        let parts = Parts {
            symbols: text("symbols").and_then(|v| all(v, symbols)),
            additive: text("additive-symbols").and_then(|v| all(v, |i| i.parse_comma_separated(|i| weighted(i, cx)))),
            negative: text("negative")
                .and_then(|v| all(v, |i| Ok::<_, cssparser::ParseError<()>>((symbol(i)?, i.try_parse(symbol).unwrap_or_else(|_| "".into()))))),
            prefix: text("prefix").and_then(|v| all(v, symbol)),
            suffix: text("suffix").and_then(|v| all(v, symbol)),
            range: text("range").and_then(|v| all(v, |i| range(i, cx))),
            pad: text("pad").and_then(|v| all(v, |i| weighted(i, cx))).map(|(length, symbol)| (length.max(0) as usize, symbol)),
            fallback: text("fallback").and_then(|v| all(v, |i| Ok(style_name(i.expect_ident()?)))),
        };
        let count = parts.symbols.as_ref().map_or(0, Vec::len);
        let valid = match &base {
            Base::System(System::Numeric | System::Alphabetic) => count >= 2,
            Base::System(System::Additive) => parts.additive.as_ref().is_some_and(|a| !a.is_empty()),
            Base::System(_) => count >= 1,
            Base::Extends(_) => parts.symbols.is_none() && parts.additive.is_none(),
        };
        valid.then_some(CounterRule { base, parts })
    }
}

fn east_asian(digits: &str, marks: &str, ones: Ones, [negative, suffix, fallback]: [&str; 3]) -> Option<CounterRule> {
    let digits: [char; 10] = digits.chars().collect::<Vec<_>>().try_into().ok()?;
    let marks: [char; 5] = marks.chars().collect::<Vec<_>>().try_into().ok()?;
    let groups = match fallback {
        "decimal" => Groups::Spaced,
        _ if negative == "マイナス" => Groups::Joined,
        _ => Groups::Zeroed,
    };
    Some(CounterRule {
        base: Base::System(System::EastAsian { digits, marks, ones, groups }),
        parts: Parts { negative: Some((negative.into(), "".into())), suffix: Some(suffix.into()), fallback: Some(fallback.into()), ..Parts::default() },
    })
}

static PREDEFINED: LazyLock<FastMap<Box<str>, Arc<CounterRule>>> = LazyLock::new(|| {
    let mut out = FastMap::default();
    let device = crate::values::Device::default();
    let cx = crate::style::root_context(&device);
    let sheet = Stylesheet::parse(include_str!("counters/predefined.css"), &mut Atoms::default(), ParseMode::UserAgent);
    for rule in &sheet.rules {
        if let Rule::Other(other) = rule
            && other.kind == OtherKind::CounterStyle
            && let Some(rule) = CounterRule::of(&other.descriptors, &cx)
        {
            out.insert(other.prelude.clone(), Arc::new(rule));
        }
    }
    let simplified = ["负", "、", "cjk-decimal"];
    let traditional = ["負", "、", "cjk-decimal"];
    let japanese = ["マイナス", "、", "cjk-decimal"];
    let korean = ["마이너스 ", ", ", "decimal"];
    for (name, rule) in [
        ("simp-chinese-informal", east_asian("零一二三四五六七八九", "十百千万亿", Ones::NotInTeens, simplified)),
        ("simp-chinese-formal", east_asian("零壹贰叁肆伍陆柒捌玖", "拾佰仟万亿", Ones::Kept, simplified)),
        ("trad-chinese-informal", east_asian("零一二三四五六七八九", "十百千萬億", Ones::NotInTeens, traditional)),
        ("trad-chinese-formal", east_asian("零壹貳參肆伍陸柒捌玖", "拾佰仟萬億", Ones::Kept, traditional)),
        ("cjk-ideographic", east_asian("零一二三四五六七八九", "十百千萬億", Ones::NotInTeens, traditional)),
        ("japanese-informal", east_asian("〇一二三四五六七八九", "十百千万億", Ones::OnlyAlone, japanese)),
        ("japanese-formal", east_asian("零壱弐参四伍六七八九", "拾百阡萬億", Ones::Kept, japanese)),
        ("korean-hangul-formal", east_asian("영일이삼사오육칠팔구", "십백천만억", Ones::Kept, korean)),
        ("korean-hanja-informal", east_asian("零一二三四五六七八九", "十百千萬億", Ones::NotBeforeTenThousand, korean)),
        ("korean-hanja-formal", east_asian("零壹貳參四五六七八九", "拾百仟萬億", Ones::Kept, korean)),
    ] {
        if let Some(rule) = rule {
            out.insert(name.into(), Arc::new(rule));
        }
    }
    let ethiopic = Parts { suffix: Some("/ ".into()), ..Parts::default() };
    out.insert("ethiopic-numeric".into(), Arc::new(CounterRule { base: Base::System(System::Ethiopic), parts: ethiopic }));
    let cyclic = |symbol: &str| {
        let parts = Parts { symbols: Some(vec![symbol.into()]), suffix: Some(" ".into()), ..Parts::default() };
        Arc::new(CounterRule { base: Base::System(System::Cyclic), parts })
    };
    for (name, symbol) in [("disc", "•"), ("circle", "◦"), ("square", "▪"), ("disclosure-open", "▾"), ("disclosure-closed", "▸")] {
        out.insert(name.into(), cyclic(symbol));
    }
    let decimal = Parts { symbols: Some(('0'..='9').map(|c| c.to_string().into()).collect()), ..Parts::default() };
    out.insert("decimal".into(), Arc::new(CounterRule { base: Base::System(System::Numeric), parts: decimal }));
    out
});

impl CounterStyles {
    pub fn set(&mut self, rules: CounterRules) {
        if rules != self.rules {
            self.rules = rules;
            self.resolved.clear();
            self.version += 1;
        }
    }

    pub fn add(&mut self, scope: TreeScope, name: &str, rule: Arc<CounterRule>) {
        if self.rules.len() < limits::RULES {
            self.rules.insert((scope, name.into()), rule);
            self.resolved.clear();
            self.version += 1;
        }
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    fn find(&self, name: &str, scopes: &[TreeScope]) -> Option<(Arc<CounterRule>, usize)> {
        for (depth, scope) in scopes.iter().enumerate() {
            if let Some(rule) = self.rules.get(&(*scope, Box::from(name))) {
                return Some((rule.clone(), depth));
            }
        }
        PREDEFINED.get(name).map(|rule| (rule.clone(), scopes.len().saturating_sub(1)))
    }

    fn resolve(&mut self, name: &str, scopes: &[TreeScope]) -> Option<Arc<Resolved>> {
        let key = (scopes.first().copied().flatten(), Box::<str>::from(name));
        if let Some(known) = self.resolved.get(&key) {
            return known.clone();
        }
        let resolved = self.flatten(name, scopes).map(Arc::new);
        if self.resolved.len() < limits::RULES {
            self.resolved.insert(key, resolved.clone());
        }
        resolved
    }

    fn chain(&self, name: &str, scopes: &[TreeScope]) -> Option<Vec<(Arc<CounterRule>, usize)>> {
        let (mut rule, mut at) = self.find(name, scopes)?;
        let mut chain = Vec::new();
        while let Base::Extends(extended) = &rule.base {
            chain.push((rule.clone(), at));
            let next = self.find(extended, scopes.get(at..).unwrap_or_default()).map(|(rule, depth)| (rule, at + depth));
            let circle = next.as_ref().and_then(|(next, _)| chain.iter().position(|(rule, _)| Arc::ptr_eq(rule, next)));
            if let Some(first) = circle {
                chain.truncate(first + 1);
            }
            (rule, at) = match next.filter(|_| circle.is_none() && chain.len() < limits::COUNTER_STYLE_CHAIN) {
                Some(next) => next,
                None => (PREDEFINED.get("decimal")?.clone(), scopes.len().saturating_sub(1)),
            };
        }
        chain.push((rule, at));
        Some(chain)
    }

    fn flatten(&self, name: &str, scopes: &[TreeScope]) -> Option<Resolved> {
        let chain = self.chain(name, scopes)?;
        let system = chain.last().and_then(|(rule, _)| match &rule.base {
            Base::System(system) => Some(*system),
            Base::Extends(_) => None,
        })?;
        fn first<T: Clone>(chain: &[(Arc<CounterRule>, usize)], part: impl Fn(&Parts) -> &Option<T>) -> Option<T> {
            chain.iter().find_map(|(rule, _)| part(&rule.parts).clone())
        }
        let fallback = chain.iter().find_map(|(rule, at)| Some((rule.parts.fallback.clone()?, *at)));
        Some(Resolved {
            system,
            symbols: first(&chain, |p| &p.symbols).unwrap_or_default(),
            additive: first(&chain, |p| &p.additive).unwrap_or_default(),
            negative: first(&chain, |p| &p.negative).unwrap_or_else(|| ("-".into(), "".into())),
            prefix: first(&chain, |p| &p.prefix).unwrap_or_default(),
            suffix: first(&chain, |p| &p.suffix).unwrap_or_else(|| ". ".into()),
            range: first(&chain, |p| &p.range).flatten(),
            pad: first(&chain, |p| &p.pad).unwrap_or_default(),
            fallback,
        })
    }

    fn of_name(&mut self, name: &str, value: i32, scopes: &[TreeScope]) -> CounterText {
        if name == "decimal" {
            return CounterText { prefix: String::new(), text: value.to_string(), suffix: String::from(". ") };
        }
        let Some(style) = self.resolve(name, scopes) else {
            return self.of_name("decimal", value, scopes);
        };
        let text = style.represent(value).unwrap_or_else(|| self.fallback(&style, value, scopes));
        CounterText { prefix: style.prefix.to_string(), text, suffix: style.suffix.to_string() }
    }

    fn fallback(&mut self, style: &Arc<Resolved>, value: i32, scopes: &[TreeScope]) -> String {
        let mut style = style.clone();
        let mut scopes = scopes;
        for _ in 0..limits::COUNTER_STYLE_CHAIN {
            let Some((name, depth)) = &style.fallback else { break };
            scopes = scopes.get(*depth..).unwrap_or_default();
            let Some(next) = self.resolve(name, scopes) else { break };
            if let Some(text) = next.represent(value) {
                return text;
            }
            style = next;
        }
        value.to_string()
    }

    pub fn text(&mut self, style: &ListStyleType, value: i32, scopes: &[TreeScope]) -> CounterText {
        match style {
            ListStyleType::None => CounterText::default(),
            ListStyleType::String(text) => CounterText { text: text.clone(), ..CounterText::default() },
            ListStyleType::Name(name) => self.of_name(name, value, scopes),
            ListStyleType::Symbols(kind, symbols) => {
                let style = Resolved {
                    system: match kind {
                        SymbolsKind::Cyclic => System::Cyclic,
                        SymbolsKind::Numeric => System::Numeric,
                        SymbolsKind::Alphabetic => System::Alphabetic,
                        SymbolsKind::Symbolic => System::Symbolic,
                        SymbolsKind::Fixed => System::Fixed(1),
                    },
                    symbols: symbols.iter().map(|s| s.as_str().into()).collect(),
                    additive: Vec::new(),
                    negative: ("-".into(), "".into()),
                    prefix: "".into(),
                    suffix: " ".into(),
                    range: None,
                    pad: (0, "".into()),
                    fallback: None,
                };
                let text = style.represent(value).unwrap_or_else(|| value.to_string());
                CounterText { prefix: String::new(), text, suffix: String::from(" ") }
            }
        }
    }
}

fn length(text: &str) -> usize {
    text.chars().count()
}

fn repeated(symbol: &str, times: usize) -> Option<String> {
    (times.saturating_mul(length(symbol)) <= limits::COUNTER_TEXT).then(|| symbol.repeat(times))
}

impl Resolved {
    fn holds(&self, value: i32) -> bool {
        let value = i64::from(value);
        match &self.range {
            Some(ranges) => ranges.iter().any(|(low, high)| (*low..=*high).contains(&value)),
            None => self.system.holds(value),
        }
    }

    fn represent(&self, value: i32) -> Option<String> {
        if !self.holds(value) {
            return None;
        }
        let negative = value < 0 && self.system.signs();
        let body = self.body(if negative { -i64::from(value) } else { i64::from(value) })?;
        let (before, after) = &self.negative;
        let signs = if negative { length(before) + length(after) } else { 0 };
        let missing = self.pad.0.saturating_sub(length(&body) + signs);
        let pad = repeated(&self.pad.1, missing)?;
        Some(match negative {
            true => format!("{before}{pad}{body}{after}"),
            false => format!("{pad}{body}"),
        })
    }

    fn symbol(&self, index: i64) -> Option<&str> {
        self.symbols.get(usize::try_from(index).ok()?).map(|s| &**s)
    }

    fn body(&self, value: i64) -> Option<String> {
        let count = self.symbols.len() as i64;
        match self.system {
            System::Cyclic => self.symbol((value - 1).checked_rem_euclid(count)?).map(String::from),
            System::Fixed(first) => self.symbol(value - i64::from(first)).map(String::from),
            System::Symbolic => {
                let index = (value >= 1).then_some(value - 1)?;
                repeated(self.symbol(index.checked_rem(count)?)?, usize::try_from(index.checked_div(count)? + 1).ok()?)
            }
            System::Alphabetic => {
                let (mut rest, mut digits) = ((value >= 1).then_some(value)?, Vec::new());
                while rest > 0 {
                    rest -= 1;
                    digits.push(self.symbol(rest.checked_rem(count)?)?);
                    rest = rest.checked_div(count)?;
                }
                Some(digits.into_iter().rev().collect())
            }
            System::Numeric => {
                let (mut rest, mut digits) = (value, Vec::new());
                while rest > 0 || digits.is_empty() {
                    digits.push(self.symbol(rest.checked_rem(count)?)?);
                    rest = rest.checked_div(count)?;
                }
                Some(digits.into_iter().rev().collect())
            }
            System::Additive => {
                if value == 0 {
                    return self.additive.iter().find(|(weight, _)| *weight == 0).map(|(_, symbol)| symbol.to_string());
                }
                let (mut rest, mut out) = (value, String::new());
                for (weight, symbol) in self.additive.iter().filter(|(weight, _)| *weight > 0) {
                    let weight = i64::from(*weight);
                    out.push_str(&repeated(symbol, usize::try_from(rest.checked_div(weight)?).ok()?)?);
                    if length(&out) > limits::COUNTER_TEXT {
                        return None;
                    }
                    rest = rest.checked_rem(weight)?;
                }
                (rest == 0).then_some(out)
            }
            System::EastAsian { digits, marks, ones, groups } => Some(east_asian_text(value, &digits, marks, ones, groups)),
            System::Ethiopic => (value >= 1).then(|| ethiopic_text(value)),
        }
    }
}

fn east_asian_text(value: i64, digits: &[char; 10], marks: [char; 5], ones: Ones, groups: Groups) -> String {
    let [ten, hundred, thousand, ten_thousand, hundred_million] = marks;
    let digit = |d: i64| usize::try_from(d).ok().and_then(|d| digits.get(d)).copied().unwrap_or_default();
    if value == 0 {
        return digit(0).to_string();
    }
    let mut out = String::new();
    let mut zero = false;
    for (unit, mark) in [(100_000_000, Some(hundred_million)), (10_000, Some(ten_thousand)), (1, None)] {
        let group = value / unit % 10_000;
        if group == 0 {
            zero = !out.is_empty();
            continue;
        }
        if groups == Groups::Spaced && !out.is_empty() {
            out.push(' ');
        }
        let mut inside = false;
        for (weight, place) in [(1000, Some(thousand)), (100, Some(hundred)), (10, Some(ten)), (1, None)] {
            let d = group / weight % 10;
            if d == 0 {
                zero = !out.is_empty();
                continue;
            }
            if std::mem::take(&mut zero) && groups == Groups::Zeroed {
                out.push(digit(0));
            }
            let silent = d == 1
                && match ones {
                    Ones::Kept => false,
                    Ones::NotInTeens => weight == 10 && !inside,
                    Ones::OnlyAlone => weight > 1,
                    Ones::NotBeforeTenThousand => weight > 1 || (unit == 10_000 && group == 1),
                };
            if !silent {
                out.push(digit(d));
            }
            out.extend(place);
            inside = true;
        }
        zero = false;
        out.extend(mark);
    }
    out
}

fn ethiopic_text(value: i64) -> String {
    let mut groups = Vec::new();
    let mut rest = value;
    while rest > 0 {
        groups.push(rest % 100);
        rest /= 100;
    }
    let letter = |base: u32, digit: i64| u32::try_from(digit).ok().and_then(|d| char::from_u32(base + d));
    let mut out = String::new();
    for (index, group) in groups.iter().copied().enumerate().rev() {
        let first = index + 1 == groups.len();
        if group != 0 && !(group == 1 && (index % 2 == 1 || (first && groups.len() > 1))) {
            if group >= 10 {
                out.extend(letter(0x1371, group / 10));
            }
            if group % 10 > 0 {
                out.extend(letter(0x1368, group % 10));
            }
        }
        if index % 2 == 1 {
            if group != 0 {
                out.push('\u{137B}');
            }
        } else if index > 0 {
            out.push('\u{137C}');
        }
    }
    out
}
