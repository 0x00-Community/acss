use cssparser::Parser;

use super::{Declaration, LonghandId};
use crate::limits;
use crate::values::background::{
    Attachment, Clip, List, Position, PositionComponent, PositionX, PositionY, Repeat, RepeatKeyword, Size, SizeLength, SizeOf, VisualBox, parse_bg_position,
    split_top_level,
};
use crate::values::image::Image;
use crate::values::length::LengthPercentage;
use crate::values::{Color, PResult, Parse, invalid};

struct Layer {
    image: Image,
    x: PositionX,
    y: PositionY,
    size: Size,
    repeat: Repeat,
    attachment: Attachment,
    origin: VisualBox,
    clip: Clip,
}

fn zero() -> PositionComponent {
    PositionComponent::Lp(LengthPercentage::Percentage(0.0))
}

fn layer(input: &mut Parser) -> PResult<(Layer, Option<Color>)> {
    let mut image = None;
    let mut position = None;
    let mut size = None;
    let mut repeat = None;
    let mut attachment = None;
    let mut boxes: Vec<VisualBox> = Vec::new();
    let mut clip = None;
    let mut color = None;
    loop {
        if image.is_none()
            && let Ok(i) = input.try_parse(Image::parse)
        {
            image = Some(i);
            continue;
        }
        if position.is_none()
            && let Ok(p) = input.try_parse(parse_bg_position)
        {
            position = Some(p);
            if input.try_parse(|i| i.expect_delim('/')).is_ok() {
                size = Some(Size::parse(input)?);
            }
            continue;
        }
        if repeat.is_none()
            && let Ok(r) = input.try_parse(Repeat::parse)
        {
            repeat = Some(r);
            continue;
        }
        if attachment.is_none()
            && let Ok(a) = input.try_parse(Attachment::parse)
        {
            attachment = Some(a);
            continue;
        }
        if boxes.len() < 2
            && let Ok(b) = input.try_parse(VisualBox::parse)
        {
            boxes.push(b);
            continue;
        }
        if clip.is_none()
            && let Ok(c) = input.try_parse(|i| match Clip::parse(i)? {
                c if c.visual.is_none() => Ok(c),
                _ => invalid(),
            })
        {
            clip = Some(c);
            continue;
        }
        if color.is_none()
            && let Ok(c) = input.try_parse(Color::parse)
        {
            color = Some(c);
            continue;
        }
        break;
    }
    if image.is_none() && position.is_none() && repeat.is_none() && attachment.is_none() && boxes.is_empty() && clip.is_none() && color.is_none() {
        return invalid();
    }
    let visual = |b: VisualBox| Clip { visual: Some(b), border_area: false, text: false };
    let (origin, clip) = match (boxes.as_slice(), clip) {
        ([], None) => (VisualBox::PaddingBox, visual(VisualBox::BorderBox)),
        ([b], None) => (*b, visual(*b)),
        ([o, c], None) => (*o, visual(*c)),
        ([], Some(c)) => (VisualBox::BorderBox, c),
        ([o], Some(c)) => (*o, c),
        _ => return invalid(),
    };
    let (x, y) = position.unwrap_or_else(|| (PositionX(Position::x(zero())), PositionY(Position::y(zero()))));
    let layer = Layer {
        image: image.unwrap_or(Image::None),
        x,
        y,
        size: size.unwrap_or(SizeOf::Explicit(SizeLength::Auto, SizeLength::Auto)),
        repeat: repeat.unwrap_or(Repeat { x: RepeatKeyword::Repeat, y: RepeatKeyword::Repeat }),
        attachment: attachment.unwrap_or(Attachment::Scroll),
        origin,
        clip,
    };
    Ok((layer, color))
}

pub fn parse_background(input: &mut Parser) -> PResult<Vec<Declaration>> {
    let mut layers = Vec::new();
    let color = loop {
        if layers.len() == limits::BACKGROUND_LAYERS {
            return invalid();
        }
        let (l, color) = layer(input)?;
        layers.push(l);
        if input.try_parse(|i| i.expect_comma()).is_ok() {
            if color.is_some() {
                return invalid();
            }
            continue;
        }
        break color;
    };
    input.expect_exhausted()?;
    let color = match color {
        Some(c) => Declaration::BackgroundColor(c),
        None => super::shorthand::value(LonghandId::BackgroundColor, "transparent")?,
    };
    let mut images = Vec::with_capacity(layers.len());
    let (mut xs, mut ys, mut sizes, mut repeats, mut attachments, mut origins, mut clips) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for l in layers {
        images.push(l.image);
        xs.push(l.x);
        ys.push(l.y);
        sizes.push(l.size);
        repeats.push(l.repeat);
        attachments.push(l.attachment);
        origins.push(l.origin);
        clips.push(l.clip);
    }
    Ok(vec![
        Declaration::BackgroundImage(List(images)),
        Declaration::BackgroundPositionX(List(xs)),
        Declaration::BackgroundPositionY(List(ys)),
        Declaration::BackgroundSize(List(sizes)),
        Declaration::BackgroundRepeat(List(repeats)),
        Declaration::BackgroundAttachment(List(attachments)),
        Declaration::BackgroundOrigin(List(origins)),
        Declaration::BackgroundClip(List(clips)),
        color,
    ])
}

pub fn parse_position(input: &mut Parser) -> PResult<Vec<Declaration>> {
    let mut xs = Vec::new();
    let mut ys = Vec::new();
    loop {
        if xs.len() == limits::BACKGROUND_LAYERS {
            return invalid();
        }
        let (x, y) = parse_bg_position(input)?;
        xs.push(x);
        ys.push(y);
        if input.try_parse(|i| i.expect_comma()).is_err() {
            break;
        }
    }
    input.expect_exhausted()?;
    Ok(vec![Declaration::BackgroundPositionX(List(xs)), Declaration::BackgroundPositionY(List(ys))])
}

fn lists(texts: &[&String]) -> Option<Vec<Vec<String>>> {
    let split: Vec<Vec<String>> = texts.iter().map(|t| split_top_level(t)).collect();
    let n = split.first()?.len();
    if split.iter().all(|l| l.len() == n) { Some(split) } else { None }
}

fn offset_form(text: &str) -> bool {
    let mut words = text.split_whitespace();
    matches!(words.next(), Some("left" | "right" | "top" | "bottom" | "x-start" | "x-end" | "y-start" | "y-end")) && words.next().is_some()
}

fn keyword_led(text: &str) -> bool {
    matches!(text.split_whitespace().next(), Some("left" | "right" | "top" | "bottom" | "center" | "x-start" | "x-end" | "y-start" | "y-end"))
}

pub(crate) fn position_pair(x: &str, y: &str) -> String {
    if offset_form(x) && !keyword_led(y) {
        return format!("{x} top {y}");
    }
    if offset_form(y) && !keyword_led(x) {
        return format!("left {x} {y}");
    }
    format!("{x} {y}")
}

pub fn join_position(x: &String, y: &String) -> String {
    let Some(split) = lists(&[x, y]) else { return String::new() };
    let (xs, ys) = match split.as_slice() {
        [xs, ys] => (xs, ys),
        _ => return String::new(),
    };
    xs.iter().zip(ys).map(|(x, y)| position_pair(x, y)).collect::<Vec<_>>().join(", ")
}

pub(crate) fn join_computed_background(texts: &[String]) -> String {
    let [image, x, y, size, repeat, attachment, origin, clip, color] = texts else { return String::new() };
    let Some(split) = lists(&[image, x, y, size, repeat, attachment, origin, clip]) else { return String::new() };
    let layers = split.first().map_or(0, Vec::len);
    let layer = |i: usize| {
        let column = |list: &Vec<String>| list.get(i).cloned().unwrap_or_default();
        let columns: Vec<String> = split.iter().map(column).collect();
        let [image, x, y, size, repeat, attachment, origin, clip] = columns.as_slice() else { return String::new() };
        let text = format!("{image} {repeat} {attachment} {} / {size} {origin} {clip}", position_pair(x, y));
        if i + 1 == layers { format!("{color} {text}") } else { text }
    };
    (0..layers).map(layer).collect::<Vec<_>>().join(", ")
}

pub fn join_background(texts: &[String]) -> String {
    let [image, x, y, size, repeat, attachment, origin, clip, color] = texts else { return String::new() };
    let Some(split) = lists(&[image, x, y, size, repeat, attachment, origin, clip]) else { return String::new() };
    let column = |i: usize, layer: usize| split.get(i).and_then(|l| l.get(layer)).map(String::as_str).unwrap_or("");
    let n = split.first().map_or(0, Vec::len);
    let mut layers = Vec::with_capacity(n);
    for i in 0..n {
        let mut parts: Vec<String> = Vec::new();
        let (image, x, y, size, repeat, attachment, origin, clip) =
            (column(0, i), column(1, i), column(2, i), column(3, i), column(4, i), column(5, i), column(6, i), column(7, i));
        if image != "none" {
            parts.push(image.to_owned());
        }
        let size_set = size != "auto";
        if size_set || x != "0%" || y != "0%" {
            parts.push(position_pair(x, y));
        }
        if size_set {
            parts.push(format!("/ {size}"));
        }
        if repeat != "repeat" {
            parts.push(repeat.to_owned());
        }
        if attachment != "scroll" {
            parts.push(attachment.to_owned());
        }
        let clip_is_box = matches!(clip, "border-box" | "padding-box" | "content-box");
        if clip_is_box {
            if origin == clip {
                if origin != "padding-box" || clip != "border-box" {
                    parts.push(origin.to_owned());
                }
            } else if origin != "padding-box" || clip != "border-box" {
                parts.push(origin.to_owned());
                parts.push(clip.to_owned());
            }
        } else {
            if origin != "border-box" {
                parts.push(origin.to_owned());
            }
            parts.push(clip.to_owned());
        }
        if i + 1 == n && color != "transparent" && color != "rgba(0, 0, 0, 0)" {
            parts.push(color.clone());
        }
        if parts.is_empty() {
            parts.push("none".to_owned());
        }
        layers.push(parts.join(" "));
    }
    layers.join(", ")
}
