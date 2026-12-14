use cssparser::Parser;

use super::shorthand::value;
use super::{Declaration, LonghandId};
use crate::limits;
use crate::values::animation::{
    AnimationDuration, AnimationName, Delay, Direction, Duration, Easing, FillMode, IterationCount, PlayState, TransitionBehavior, TransitionProperty,
};
use crate::values::background::{List, split_top_level};
use crate::values::{PResult, Parse, ToCss, invalid};

fn css<T: ToCss>(item: &Option<T>, default: &str) -> String {
    item.as_ref().map_or_else(|| default.to_owned(), ToCss::css)
}

fn typed<S, T: Parse + Clone>(list: &[S], get: impl Fn(&S) -> &Option<T>, default: &str) -> PResult<List<T>> {
    let mut p = Parser::new(default);
    let fallback = p.parse_entirely(T::parse)?;
    Ok(List(list.iter().map(|s| get(s).clone().unwrap_or_else(|| fallback.clone())).collect()))
}

fn items<T>(input: &mut Parser, mut one: impl FnMut(&mut Parser) -> PResult<T>) -> PResult<Vec<T>> {
    let mut out = Vec::new();
    loop {
        if out.len() == limits::BACKGROUND_LAYERS {
            return invalid();
        }
        out.push(input.parse_until_before(cssparser::Delimiter::Comma, |i| {
            let item = one(i)?;
            i.expect_exhausted()?;
            Ok(item)
        })?);
        if input.try_parse(|i| i.expect_comma()).is_err() {
            return Ok(out);
        }
    }
}

fn column<T>(list: &[T], text: impl Fn(&T) -> String) -> String {
    list.iter().map(text).collect::<Vec<_>>().join(", ")
}

#[derive(Default)]
struct Transition {
    property: Option<Option<TransitionProperty>>,
    duration: Option<Duration>,
    easing: Option<Easing>,
    delay: Option<Delay>,
    behavior: Option<TransitionBehavior>,
}

fn single_transition(input: &mut Parser) -> PResult<Transition> {
    let mut t = Transition::default();
    let mut any = false;
    loop {
        if t.easing.is_none()
            && let Ok(e) = input.try_parse(Easing::parse)
        {
            t.easing = Some(e);
        } else if t.behavior.is_none()
            && let Ok(b) = input.try_parse(TransitionBehavior::parse)
        {
            t.behavior = Some(b);
        } else if t.duration.is_none()
            && let Ok(d) = input.try_parse(Duration::parse)
        {
            t.duration = Some(d);
        } else if t.duration.is_some()
            && t.delay.is_none()
            && let Ok(d) = input.try_parse(Delay::parse)
        {
            t.delay = Some(d);
        } else if t.property.is_none()
            && let Ok(p) = input.try_parse(TransitionProperty::parse_single)
        {
            t.property = Some(p);
        } else {
            break;
        }
        any = true;
    }
    if any { Ok(t) } else { invalid() }
}

pub fn parse_transition(input: &mut Parser) -> PResult<Vec<Declaration>> {
    use LonghandId as L;
    let list = items(input, single_transition)?;
    let none = |t: &Transition| matches!(t.property, Some(None));
    if list.len() > 1 && list.iter().any(none) {
        return invalid();
    }
    let property = column(&list, |t| match &t.property {
        Some(None) => "none".to_owned(),
        Some(Some(p)) => p.css(),
        None => "all".to_owned(),
    });
    Ok(vec![
        value(L::TransitionProperty, &property)?,
        Declaration::TransitionDuration(typed(&list, |t| &t.duration, "0s")?),
        Declaration::TransitionTimingFunction(typed(&list, |t| &t.easing, "ease")?),
        Declaration::TransitionDelay(typed(&list, |t| &t.delay, "0s")?),
        Declaration::TransitionBehavior(typed(&list, |t| &t.behavior, "normal")?),
    ])
}

fn at(list: &[String], i: usize) -> &str {
    list.get(i).map(String::as_str).unwrap_or("")
}

fn columns(texts: &[String]) -> Option<Vec<Vec<String>>> {
    let split: Vec<Vec<String>> = texts.iter().map(|t| split_top_level(t)).collect();
    let n = split.first()?.len();
    if split.iter().all(|l| l.len() == n) { Some(split) } else { None }
}

pub fn join_animation_range(starts: &str, ends: &str) -> String {
    let texts = [starts.to_owned(), ends.to_owned()];
    let Some(split) = columns(&texts) else { return String::new() };
    let [starts, ends] = split.as_slice() else { return String::new() };
    let items: Vec<String> = starts
        .iter()
        .zip(ends)
        .map(|(start, end)| {
            let name = start.split(' ').next().filter(|w| crate::values::animation::RANGE_NAMES.contains(w));
            let implied = match name {
                Some(n) => end == n,
                None => end == "normal" || end == "100%",
            };
            if implied { start.clone() } else { format!("{start} {end}") }
        })
        .collect();
    items.join(", ")
}

pub fn join_timeline(texts: &[String]) -> String {
    let Some(split) = columns(texts) else { return String::new() };
    let (names, axes, insets) = match split.as_slice() {
        [names, axes] => (names, axes, None),
        [names, axes, insets] => (names, axes, Some(insets)),
        _ => return String::new(),
    };
    let item = |i: usize| {
        let mut parts = vec![at(names, i)];
        parts.extend(Some(at(axes, i)).filter(|a| *a != "block"));
        parts.extend(insets.map(|insets| at(insets, i)).filter(|inset| *inset != "auto"));
        parts.join(" ")
    };
    (0..names.len()).map(item).collect::<Vec<_>>().join(", ")
}

pub fn join_transition(texts: &[String]) -> String {
    let Some(split) = columns(texts) else { return String::new() };
    let [property, duration, easing, delay, behavior] = split.as_slice() else { return String::new() };
    let mut out = Vec::with_capacity(property.len());
    for i in 0..property.len() {
        let (property, duration, easing, delay, behavior) = (at(property, i), at(duration, i), at(easing, i), at(delay, i), at(behavior, i));
        let mut parts: Vec<&str> = Vec::new();
        if property != "all" {
            parts.push(property);
        }
        if duration != "0s" || delay != "0s" {
            parts.push(duration);
        }
        if easing != "ease" {
            parts.push(easing);
        }
        if delay != "0s" {
            parts.push(delay);
        }
        if behavior != "normal" {
            parts.push(behavior);
        }
        out.push(if parts.is_empty() { "all".to_owned() } else { parts.join(" ") });
    }
    out.join(", ")
}

#[derive(Default)]
struct Animation {
    duration: Option<AnimationDuration>,
    easing: Option<Easing>,
    delay: Option<Delay>,
    count: Option<IterationCount>,
    direction: Option<Direction>,
    fill: Option<FillMode>,
    play: Option<PlayState>,
    name: Option<AnimationName>,
}

fn single_animation(input: &mut Parser) -> PResult<Animation> {
    let mut a = Animation::default();
    let mut any = false;
    loop {
        if a.duration.is_none()
            && let Ok(d) = input.try_parse(AnimationDuration::parse)
        {
            a.duration = Some(d);
        } else if a.duration.is_some()
            && a.delay.is_none()
            && let Ok(d) = input.try_parse(Delay::parse)
        {
            a.delay = Some(d);
        } else if a.easing.is_none()
            && let Ok(e) = input.try_parse(Easing::parse)
        {
            a.easing = Some(e);
        } else if a.count.is_none()
            && let Ok(c) = input.try_parse(IterationCount::parse)
        {
            a.count = Some(c);
        } else if a.direction.is_none()
            && let Ok(d) = input.try_parse(Direction::parse)
        {
            a.direction = Some(d);
        } else if a.fill.is_none()
            && let Ok(f) = input.try_parse(FillMode::parse)
        {
            a.fill = Some(f);
        } else if a.play.is_none()
            && let Ok(p) = input.try_parse(PlayState::parse)
        {
            a.play = Some(p);
        } else if a.name.is_none()
            && let Ok(n) = input.try_parse(AnimationName::parse)
        {
            a.name = Some(n);
        } else {
            break;
        }
        any = true;
    }
    if any { Ok(a) } else { invalid() }
}

pub fn parse_animation(input: &mut Parser) -> PResult<Vec<Declaration>> {
    use LonghandId as L;
    let list = items(input, single_animation)?;
    Ok(vec![
        value(L::AnimationName, &column(&list, |a| css(&a.name, "none")))?,
        Declaration::AnimationDuration(typed(&list, |a| &a.duration, "auto")?),
        Declaration::AnimationTimingFunction(typed(&list, |a| &a.easing, "ease")?),
        Declaration::AnimationDelay(typed(&list, |a| &a.delay, "0s")?),
        Declaration::AnimationIterationCount(typed(&list, |a| &a.count, "1")?),
        Declaration::AnimationDirection(typed(&list, |a| &a.direction, "normal")?),
        Declaration::AnimationFillMode(typed(&list, |a| &a.fill, "none")?),
        Declaration::AnimationPlayState(typed(&list, |a| &a.play, "running")?),
        value(L::AnimationTimeline, "auto")?,
    ])
}

pub fn join_animation(texts: &[String], computed: bool) -> String {
    let [rest @ .., timeline] = texts else { return String::new() };
    if timeline != "auto" {
        return String::new();
    }
    let Some(split) = columns(rest) else { return String::new() };
    let [name, duration, easing, delay, count, direction, fill, play] = split.as_slice() else { return String::new() };
    let mut out = Vec::with_capacity(name.len());
    for i in 0..name.len() {
        let (name, duration, easing, delay) = (at(name, i), at(duration, i), at(easing, i), at(delay, i));
        let (count, direction, fill, play) = (at(count, i), at(direction, i), at(fill, i), at(play, i));
        let unset_duration = duration == "auto" || (computed && duration == "0s");
        let named = |words: &[&str]| name != "none" && words.contains(&name);
        let mut parts: Vec<&str> = Vec::new();
        if !unset_duration || delay != "0s" {
            parts.push(duration);
        }
        if easing != "ease" || named(&["linear", "ease", "ease-in", "ease-out", "ease-in-out", "step-start", "step-end"]) {
            parts.push(easing);
        }
        if delay != "0s" {
            parts.push(delay);
        }
        if count != "1" || named(&["infinite"]) {
            parts.push(count);
        }
        if direction != "normal" || named(&["normal", "reverse", "alternate", "alternate-reverse"]) {
            parts.push(direction);
        }
        if fill != "none" || named(&["forwards", "backwards", "both"]) {
            parts.push(fill);
        }
        if play != "running" || named(&["running", "paused"]) {
            parts.push(play);
        }
        if name != "none" || parts.is_empty() {
            parts.push(name);
        }
        out.push(parts.join(" "));
    }
    out.join(", ")
}
