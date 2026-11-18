use cssparser::Parser;

use super::Declaration;
use crate::limits;
use crate::values::background::{
    List, Position, PositionComponent, PositionX, PositionY, Repeat, RepeatKeyword, Size, SizeLength, SizeOf, parse_position, split_top_level,
};
use crate::values::image::Image;
use crate::values::length::LengthPercentage;
use crate::values::mask::{Composite, CoordBox, MaskClip, MaskMode};
use crate::values::transform::PositionPair;
use crate::values::{PResult, Parse, invalid};

struct Layer {
    image: Image,
    position: PositionPair,
    size: Size,
    repeat: Repeat,
    origin: CoordBox,
    clip: MaskClip,
    composite: Composite,
    mode: MaskMode,
}

fn layer(input: &mut Parser) -> PResult<Layer> {
    let mut image = None;
    let mut position = None;
    let mut size = None;
    let mut repeat = None;
    let mut boxes: Vec<CoordBox> = Vec::new();
    let mut no_clip = false;
    let mut composite = None;
    let mut mode = None;
    let mut any = false;
    loop {
        if image.is_none()
            && let Ok(i) = input.try_parse(Image::parse)
        {
            image = Some(i);
        } else if position.is_none()
            && let Ok(p) = input.try_parse(parse_position)
        {
            position = Some(p);
            if input.try_parse(|i| i.expect_delim('/')).is_ok() {
                size = Some(Size::parse(input)?);
            }
        } else if repeat.is_none()
            && let Ok(r) = input.try_parse(Repeat::parse)
        {
            repeat = Some(r);
        } else if boxes.len() < 2
            && let Ok(b) = input.try_parse(CoordBox::parse)
        {
            boxes.push(b);
        } else if !no_clip && input.try_parse(|i| i.expect_ident_matching("no-clip")).is_ok() {
            no_clip = true;
        } else if composite.is_none()
            && let Ok(c) = input.try_parse(Composite::parse)
        {
            composite = Some(c);
        } else if mode.is_none()
            && let Ok(m) = input.try_parse(MaskMode::parse)
        {
            mode = Some(m);
        } else {
            break;
        }
        any = true;
    }
    if !any {
        return invalid();
    }
    let same = |b: CoordBox| MaskClip::from_keyword(b.keyword()).unwrap_or(MaskClip::BorderBox);
    let (origin, clip) = match (boxes.as_slice(), no_clip) {
        ([], false) => (CoordBox::BorderBox, MaskClip::BorderBox),
        ([b], false) => (*b, same(*b)),
        ([o, c], false) => (*o, same(*c)),
        ([], true) => (CoordBox::BorderBox, MaskClip::NoClip),
        ([o], true) => (*o, MaskClip::NoClip),
        _ => return invalid(),
    };
    let zero = || PositionComponent::Lp(LengthPercentage::Percentage(0.0));
    let (x, y) = position.unwrap_or_else(|| (PositionX(Position::x(zero())), PositionY(Position::y(zero()))));
    Ok(Layer {
        image: image.unwrap_or(Image::None),
        position: PositionPair { x, y },
        size: size.unwrap_or(SizeOf::Explicit(SizeLength::Auto, SizeLength::Auto)),
        repeat: repeat.unwrap_or(Repeat { x: RepeatKeyword::Repeat, y: RepeatKeyword::Repeat }),
        origin,
        clip,
        composite: composite.unwrap_or(Composite::Add),
        mode: mode.unwrap_or(MaskMode::MatchSource),
    })
}

pub fn parse_mask(input: &mut Parser) -> PResult<Vec<Declaration>> {
    let (mut images, mut positions, mut sizes, mut repeats) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut origins, mut clips, mut composites, mut modes) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    loop {
        if images.len() == limits::BACKGROUND_LAYERS {
            return invalid();
        }
        let l = layer(input)?;
        images.push(l.image);
        positions.push(l.position);
        sizes.push(l.size);
        repeats.push(l.repeat);
        origins.push(l.origin);
        clips.push(l.clip);
        composites.push(l.composite);
        modes.push(l.mode);
        if input.try_parse(|i| i.expect_comma()).is_err() {
            break;
        }
    }
    input.expect_exhausted()?;
    Ok(vec![
        Declaration::MaskImage(List(images)),
        Declaration::MaskPosition(List(positions)),
        Declaration::MaskSize(List(sizes)),
        Declaration::MaskRepeat(List(repeats)),
        Declaration::MaskOrigin(List(origins)),
        Declaration::MaskClip(List(clips)),
        Declaration::MaskComposite(List(composites)),
        Declaration::MaskMode(List(modes)),
    ])
}

pub fn join_mask(texts: &[String]) -> String {
    let split: Vec<Vec<String>> = texts.iter().map(|t| split_top_level(t)).collect();
    let [image, position, size, repeat, origin, clip, composite, mode] = split.as_slice() else { return String::new() };
    let n = image.len();
    if split.iter().any(|l| l.len() != n) {
        return String::new();
    }
    let at = |list: &[String], i: usize| list.get(i).cloned().unwrap_or_default();
    let mut layers = Vec::with_capacity(n);
    for i in 0..n {
        let (image, position, size, repeat) = (at(image, i), at(position, i), at(size, i), at(repeat, i));
        let (origin, clip, composite, mode) = (at(origin, i), at(clip, i), at(composite, i), at(mode, i));
        let mut parts: Vec<String> = Vec::new();
        if image != "none" {
            parts.push(image);
        }
        if size != "auto" {
            parts.push(format!("{position} / {size}"));
        } else if position != "0% 0%" {
            parts.push(position);
        }
        if repeat != "repeat" {
            parts.push(repeat);
        }
        if origin == clip {
            if origin != "border-box" {
                parts.push(origin);
            }
        } else if origin == "border-box" && clip == "no-clip" {
            parts.push(clip);
        } else {
            parts.push(format!("{origin} {clip}"));
        }
        if composite != "add" {
            parts.push(composite);
        }
        if mode != "match-source" {
            parts.push(mode);
        }
        layers.push(if parts.is_empty() { "none".to_owned() } else { parts.join(" ") });
    }
    layers.join(", ")
}
