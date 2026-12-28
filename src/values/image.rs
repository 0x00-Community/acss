use cssparser::{Parser, Token};

use super::calc::{Accept, Base, Calc, Node, Unit, is_math_function, parse_math_function};
use super::color::mix::{Pct, Percent};
use super::color::{Color, ComputedColor};
use super::gradient::{ComputedGradient, Gradient};
use super::{Context, PResult, Parse, ToComputed, ToCss, Uses, invalid, write_string};

#[derive(Clone, PartialEq, Debug)]
pub enum ImageOf<G, C> {
    None,
    Url(Url),
    Gradient(Box<G>),
    Set(Vec<SetOption<G, C>>),
    Solid(C),
    Src(Url),
    LightDark(Box<ImageOf<G, C>>, Box<ImageOf<G, C>>),
    CrossFade(Vec<CrossFadeItem<G, C>>),
}

#[derive(Clone, PartialEq, Debug)]
pub enum CrossFadeSource<G, C> {
    Image(Box<ImageOf<G, C>>),
    Color(C),
}

#[derive(Clone, PartialEq, Debug)]
pub struct CrossFadeItem<G, C> {
    pub source: CrossFadeSource<G, C>,
    pub percent: Option<Pct>,
}

#[derive(Clone, PartialEq, Debug)]
pub enum SetResolution {
    Value(f32, Unit),
    Calc(Box<Calc>),
    Dppx(f32),
}

#[derive(Clone, PartialEq, Debug)]
pub struct SetOption<G, C> {
    pub image: ImageOf<G, C>,
    pub resolution: SetResolution,
    pub mime: Option<Box<str>>,
}

fn set_resolution(input: &mut Parser) -> PResult<SetResolution> {
    let token = input.next()?.clone();
    match token {
        Token::Dimension { value, ref unit, .. } => match Unit::from_name(unit) {
            Some(u) if u.base() == Some(Base::Resolution) && value >= 0.0 => Ok(SetResolution::Value(value, u)),
            _ => invalid(),
        },
        Token::Function(ref name) if is_math_function(name) => {
            let name = name.to_string();
            Ok(SetResolution::Calc(Box::new(parse_math_function(input, &name, Accept::Resolution)?)))
        }
        _ => invalid(),
    }
}

fn set_option(input: &mut Parser) -> PResult<SetOption<Gradient, Color>> {
    let image = if let Ok(text) = input.try_parse(|i| i.expect_string().map(|s| s.as_ref().to_owned())) {
        ImageOf::Url(Url::plain(text))
    } else {
        match Image::parse(input)? {
            ImageOf::None | ImageOf::Set(_) => return invalid(),
            image => image,
        }
    };
    let mut resolution = None;
    let mut mime = None;
    for _ in 0..2 {
        if resolution.is_none()
            && let Ok(r) = input.try_parse(set_resolution)
        {
            resolution = Some(r);
            continue;
        }
        if mime.is_none()
            && let Ok(m) = input.try_parse(|i| {
                i.expect_function_matching("type")?;
                i.parse_nested_block(|i| -> PResult<Box<str>> { Ok(Box::<str>::from(i.expect_string()?.as_ref())) })
            })
        {
            mime = Some(m);
            continue;
        }
        break;
    }
    Ok(SetOption { image, resolution: resolution.unwrap_or(SetResolution::Value(1.0, Unit::X)), mime })
}

impl ToCss for SetResolution {
    fn to_css(&self, dest: &mut String) {
        match self {
            SetResolution::Value(v, u) => {
                super::write_number(dest, *v);
                dest.push_str(u.name());
            }
            SetResolution::Calc(c) => c.to_css(dest),
            SetResolution::Dppx(v) => {
                super::write_number(dest, *v);
                dest.push_str("dppx");
            }
        }
    }
}

impl SetResolution {
    fn compute(&self, cx: &Context) -> SetResolution {
        let dppx = match self {
            SetResolution::Value(v, u) => v * u.canonical_factor().unwrap_or(1.0),
            SetResolution::Calc(c) => match c.compute(cx) {
                Node::Leaf(l) => l.value * l.unit.canonical_factor().unwrap_or(1.0),
                _ => 1.0,
            },
            SetResolution::Dppx(v) => *v,
        };
        SetResolution::Dppx(super::finite(dppx).max(0.0))
    }
}

pub type Image = ImageOf<Gradient, Color>;
pub type ComputedImage = ImageOf<ComputedGradient, ComputedColor>;

fn parse_image_function(input: &mut Parser) -> PResult<Image> {
    input.expect_function_matching("image")?;
    input.parse_nested_block(|i| {
        if let Ok(url) = i.try_parse(parse_url) {
            i.expect_exhausted()?;
            return Ok(ImageOf::Src(url));
        }
        let color = Color::parse(i)?;
        i.expect_exhausted()?;
        Ok(ImageOf::Solid(color))
    })
}

fn cross_fade_source(input: &mut Parser) -> PResult<CrossFadeSource<Gradient, Color>> {
    if let Ok(color) = input.try_parse(Color::parse) {
        return Ok(CrossFadeSource::Color(color));
    }
    Ok(CrossFadeSource::Image(Box::new(Image::parse(input)?)))
}

fn cross_fade_item(input: &mut Parser) -> PResult<CrossFadeItem<Gradient, Color>> {
    if let Ok(percent) = input.try_parse(Pct::parse) {
        return Ok(CrossFadeItem { source: cross_fade_source(input)?, percent: Some(percent) });
    }
    let source = cross_fade_source(input)?;
    let percent = input.try_parse(Pct::parse).ok();
    Ok(CrossFadeItem { source, percent })
}

fn old_cross_fade(input: &mut Parser) -> PResult<Image> {
    let from = Image::parse(input)?;
    input.expect_comma()?;
    let to = Image::parse(input)?;
    input.expect_comma()?;
    let amount = match input.next()? {
        Token::Number { value, .. } => *value,
        Token::Percentage { unit_value, .. } => *unit_value,
        _ => return invalid(),
    };
    input.expect_exhausted()?;
    let amount = amount.clamp(0.0, 1.0) * 100.0;
    let item = |image, percent| CrossFadeItem { source: CrossFadeSource::Image(Box::new(image)), percent: Some(Pct::Value(percent)) };
    Ok(ImageOf::CrossFade(vec![item(from, 100.0 - amount), item(to, amount)]))
}

impl CrossFadeItem<ComputedGradient, ComputedColor> {
    pub fn percent(&self) -> Option<f32> {
        self.percent.as_ref().and_then(Percent::literal)
    }
}

fn parse_cross_fade(input: &mut Parser) -> PResult<Image> {
    let name = input.expect_function()?.to_ascii_lowercase();
    if name == "-webkit-cross-fade" {
        return input.parse_nested_block(old_cross_fade);
    }
    if name != "cross-fade" {
        return invalid();
    }
    let mut count = 0usize;
    let items = input.parse_nested_block(|i| {
        i.parse_comma_separated(|i| {
            count = count.saturating_add(1);
            if count > crate::limits::BACKGROUND_LAYERS { invalid() } else { cross_fade_item(i) }
        })
    })?;
    Ok(ImageOf::CrossFade(items))
}

fn parse_light_dark(input: &mut Parser) -> PResult<Image> {
    input.expect_function_matching("light-dark")?;
    input.parse_nested_block(|i| {
        let light = Image::parse(i)?;
        i.expect_comma()?;
        let dark = Image::parse(i)?;
        i.expect_exhausted()?;
        Ok(ImageOf::LightDark(Box::new(light), Box::new(dark)))
    })
}

#[derive(Clone, PartialEq, Debug)]
pub struct Url {
    pub href: String,
    pub modifiers: Option<Box<str>>,
}

impl Url {
    pub fn plain(href: String) -> Url {
        Url { href, modifiers: None }
    }
}

const REFERRER_POLICIES: &[&str] = &[
    "no-referrer",
    "no-referrer-when-downgrade",
    "same-origin",
    "origin",
    "strict-origin",
    "origin-when-cross-origin",
    "strict-origin-when-cross-origin",
    "unsafe-url",
];

fn url_modifiers(input: &mut Parser) -> PResult<Option<Box<str>>> {
    let (mut cross_origin, mut integrity, mut referrer) = (None, None, None);
    while !input.is_exhausted() {
        let name = input.expect_function()?.to_ascii_lowercase();
        input.parse_nested_block(|i| {
            match name.as_str() {
                "cross-origin" if cross_origin.is_none() => {
                    let word = i.expect_ident()?.to_ascii_lowercase();
                    if word != "anonymous" && word != "use-credentials" {
                        return invalid();
                    }
                    cross_origin = Some(word);
                }
                "integrity" if integrity.is_none() => integrity = Some(i.expect_string()?.as_ref().to_owned()),
                "referrer-policy" if referrer.is_none() => {
                    let word = i.expect_ident()?.to_ascii_lowercase();
                    match REFERRER_POLICIES.iter().find(|p| **p == word) {
                        Some(policy) => referrer = Some(*policy),
                        None => return invalid(),
                    }
                }
                _ => return invalid(),
            }
            i.expect_exhausted()?;
            Ok(())
        })?;
    }
    let mut text = String::new();
    if let Some(c) = cross_origin {
        text.push_str(&format!(" cross-origin({c})"));
    }
    if let Some(s) = integrity {
        text.push_str(" integrity(");
        write_string(&mut text, &s);
        text.push(')');
    }
    if let Some(r) = referrer {
        text.push_str(&format!(" referrer-policy({r})"));
    }
    Ok(if text.is_empty() { None } else { Some(text.into()) })
}

pub fn parse_url(input: &mut Parser) -> PResult<Url> {
    let token = input.next()?.clone();
    match token {
        Token::UnquotedUrl(url) => Ok(Url::plain(url.as_ref().to_owned())),
        Token::Function(ref name) if name.eq_ignore_ascii_case("url") || name.eq_ignore_ascii_case("src") => input.parse_nested_block(|i| {
            let href = i.expect_string()?.as_ref().to_owned();
            Ok(Url { href, modifiers: url_modifiers(i)? })
        }),
        _ => invalid(),
    }
}

pub fn resolve_url(cx: &Context, url: &Url) -> Url {
    let trimmed = url.href.trim_matches(|c: char| c <= ' ');
    let href = match cx.base.get() {
        _ if trimmed.starts_with('#') => trimmed.to_owned(),
        Some(base) if !url.href.is_empty() => base.join(&url.href).map_or_else(|_| url.href.clone(), String::from),
        _ => url.href.clone(),
    };
    Url { href, modifiers: url.modifiers.clone() }
}

pub fn write_url(dest: &mut String, url: &Url) {
    dest.push_str("url(");
    write_string(dest, &url.href);
    if let Some(m) = &url.modifiers {
        dest.push_str(m);
    }
    dest.push(')');
}

impl Parse for Image {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return Ok(ImageOf::None);
        }
        if let Ok(url) = input.try_parse(parse_url) {
            return Ok(ImageOf::Url(url));
        }
        if let Ok(image) = input.try_parse(parse_image_function) {
            return Ok(image);
        }
        if let Ok(image) = input.try_parse(parse_light_dark) {
            return Ok(image);
        }
        if let Ok(image) = input.try_parse(parse_cross_fade) {
            return Ok(image);
        }
        let set = input.try_parse(|i| {
            let name = i.expect_function()?.to_ascii_lowercase();
            if name != "image-set" && name != "-webkit-image-set" {
                return invalid();
            }
            let mut count = 0usize;
            i.parse_nested_block(|i| {
                i.parse_comma_separated(|i| {
                    count = count.saturating_add(1);
                    if count > crate::limits::BACKGROUND_LAYERS { invalid() } else { set_option(i) }
                })
            })
        });
        if let Ok(options) = set {
            return Ok(ImageOf::Set(options));
        }
        Ok(ImageOf::Gradient(Box::new(Gradient::parse(input)?)))
    }
}

impl<G: ToCss, C: ToCss> ToCss for ImageOf<G, C> {
    fn to_css(&self, dest: &mut String) {
        match self {
            ImageOf::None => dest.push_str("none"),
            ImageOf::Solid(c) => {
                dest.push_str("image(");
                c.to_css(dest);
                dest.push(')');
            }
            ImageOf::Src(url) => {
                dest.push_str("image(");
                write_url(dest, url);
                dest.push(')');
            }
            ImageOf::LightDark(light, dark) => {
                dest.push_str("light-dark(");
                light.to_css(dest);
                dest.push_str(", ");
                dark.to_css(dest);
                dest.push(')');
            }
            ImageOf::Url(url) => write_url(dest, url),
            ImageOf::Gradient(g) => g.to_css(dest),
            ImageOf::CrossFade(items) => {
                dest.push_str("cross-fade(");
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        dest.push_str(", ");
                    }
                    match &item.source {
                        CrossFadeSource::Image(image) => image.to_css(dest),
                        CrossFadeSource::Color(color) => color.to_css(dest),
                    }
                    if let Some(percent) = &item.percent {
                        dest.push(' ');
                        percent.write(dest);
                    }
                }
                dest.push(')');
            }
            ImageOf::Set(options) => {
                dest.push_str("image-set(");
                for (i, option) in options.iter().enumerate() {
                    if i > 0 {
                        dest.push_str(", ");
                    }
                    option.image.to_css(dest);
                    dest.push(' ');
                    option.resolution.to_css(dest);
                    if let Some(mime) = &option.mime {
                        dest.push_str(" type(");
                        write_string(dest, mime);
                        dest.push(')');
                    }
                }
                dest.push(')');
            }
        }
    }
}

impl ToComputed for Image {
    type Computed = ComputedImage;
    fn to_computed(&self, cx: &Context) -> ComputedImage {
        match self {
            ImageOf::None => ImageOf::None,
            ImageOf::Url(url) => ImageOf::Url(resolve_url(cx, url)),
            ImageOf::Gradient(g) => ImageOf::Gradient(Box::new(g.to_computed(cx))),
            ImageOf::Set(options) => ImageOf::Set(
                options.iter().map(|o| SetOption { image: o.image.to_computed(cx), resolution: o.resolution.compute(cx), mime: o.mime.clone() }).collect(),
            ),
            ImageOf::Solid(c) => ImageOf::Solid(c.to_computed(cx)),
            ImageOf::Src(url) => ImageOf::Src(resolve_url(cx, url)),
            ImageOf::CrossFade(items) => ImageOf::CrossFade(
                items
                    .iter()
                    .map(|item| CrossFadeItem {
                        source: match &item.source {
                            CrossFadeSource::Image(image) => CrossFadeSource::Image(Box::new(image.to_computed(cx))),
                            CrossFadeSource::Color(color) => CrossFadeSource::Color(color.to_computed(cx)),
                        },
                        percent: item.percent.as_ref().map(|p| Pct::Value(p.compute(cx))),
                    })
                    .collect(),
            ),
            ImageOf::LightDark(light, dark) => {
                cx.note(Uses::COLOR_SCHEME);
                match if cx.dark { dark.to_computed(cx) } else { light.to_computed(cx) } {
                    ImageOf::None => ImageOf::Solid(ComputedColor::TRANSPARENT),
                    image => image,
                }
            }
        }
    }
}

impl ComputedImage {
    pub fn used(&self, dppx: f32, can_show: impl Fn(&str) -> bool) -> (&ComputedImage, f32) {
        let ImageOf::Set(options) = self else {
            return (self, 1.0);
        };
        let mut best: Option<(&ComputedImage, f32)> = None;
        for option in options.iter().filter(|o| o.mime.as_deref().is_none_or(&can_show)) {
            let SetResolution::Dppx(density) = option.resolution else {
                continue;
            };
            let is_better = best.is_none_or(|(_, chosen)| match (density >= dppx, chosen >= dppx) {
                (true, true) => density < chosen,
                (false, false) => density > chosen,
                (enough, _) => enough,
            });
            if is_better {
                best = Some((&option.image, density));
            }
        }
        best.filter(|(_, density)| *density > 0.0).unwrap_or((&ImageOf::None, 1.0))
    }

    fn resolved(&self, cx: &super::ResolveContext) -> ComputedImage {
        let absolute = |color: &ComputedColor| ComputedColor::Absolute(color.resolve(cx.color));
        match self {
            ImageOf::Gradient(gradient) => {
                let mut resolved = (**gradient).clone();
                for stop in &mut resolved.stops {
                    if let super::gradient::Stop::Color(color, _) = stop {
                        *color = absolute(color);
                    }
                }
                ImageOf::Gradient(Box::new(resolved))
            }
            ImageOf::Solid(color) => ImageOf::Solid(absolute(color)),
            ImageOf::CrossFade(items) => ImageOf::CrossFade(
                items
                    .iter()
                    .map(|item| CrossFadeItem {
                        source: match &item.source {
                            CrossFadeSource::Image(image) => CrossFadeSource::Image(Box::new(image.resolved(cx))),
                            CrossFadeSource::Color(color) => CrossFadeSource::Color(absolute(color)),
                        },
                        percent: item.percent.clone(),
                    })
                    .collect(),
            ),
            other => other.clone(),
        }
    }
}

impl super::ToResolved for ComputedImage {
    fn to_resolved(&self, cx: &super::ResolveContext, dest: &mut String) {
        self.resolved(cx).to_css(dest);
    }
}

pub type Images = super::background::List<Image>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_set_gives_the_least_dense_image_that_is_dense_enough() {
        let option = |href: &str, dppx, mime: Option<&str>| SetOption {
            image: ImageOf::Url(Url::plain(href.to_owned())),
            resolution: SetResolution::Dppx(dppx),
            mime: mime.map(Into::into),
        };
        let set = ComputedImage::Set(vec![option("a", 2.0, None), option("b", 1.0, None), option("c", 1.0, None), option("d", 1.5, Some("image/nope"))]);
        let used = |image: &ComputedImage, dppx| match image.used(dppx, |mime| mime != "image/nope") {
            (ImageOf::Url(url), density) => (url.href.clone(), density),
            _ => (String::new(), 0.0),
        };
        assert_eq!(used(&set, 1.0), ("b".to_owned(), 1.0));
        assert_eq!(used(&set, 1.25), ("a".to_owned(), 2.0));
        assert_eq!(used(&set, 3.0), ("a".to_owned(), 2.0));
        assert_eq!(used(&ComputedImage::Set(vec![option("a", 0.0, None)]), 1.0), (String::new(), 0.0));
        assert_eq!(used(&ImageOf::Url(Url::plain("e".to_owned())), 2.0), ("e".to_owned(), 1.0));
    }
}
