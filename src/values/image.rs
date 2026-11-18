use cssparser::{Parser, Token};

use super::calc::{Accept, Base, Calc, Node, Unit, is_math_function, parse_math_function};
use super::gradient::{ComputedGradient, Gradient};
use super::{Context, PResult, Parse, ToComputed, ToCss, invalid, write_string};

#[derive(Clone, PartialEq, Debug)]
pub enum ImageOf<G> {
    None,
    Url(String),
    Gradient(Box<G>),
    Set(Vec<SetOption<G>>),
}

#[derive(Clone, PartialEq, Debug)]
pub enum SetResolution {
    Value(f32, Unit),
    Calc(Box<Calc>),
    Dppx(f32),
}

#[derive(Clone, PartialEq, Debug)]
pub struct SetOption<G> {
    pub image: ImageOf<G>,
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

fn set_option(input: &mut Parser) -> PResult<SetOption<Gradient>> {
    let image = if let Ok(text) = input.try_parse(|i| i.expect_string().map(|s| s.as_ref().to_owned())) {
        ImageOf::Url(text)
    } else if let Ok(url) = input.try_parse(parse_url) {
        ImageOf::Url(url)
    } else {
        ImageOf::Gradient(Box::new(Gradient::parse(input)?))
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

pub type Image = ImageOf<Gradient>;
pub type ComputedImage = ImageOf<ComputedGradient>;

pub fn parse_url(input: &mut Parser) -> PResult<String> {
    let token = input.next()?.clone();
    match token {
        Token::UnquotedUrl(url) => Ok(url.as_ref().to_owned()),
        Token::Function(ref name) if name.eq_ignore_ascii_case("url") || name.eq_ignore_ascii_case("src") => {
            input.parse_nested_block(|i| Ok(i.expect_string()?.as_ref().to_owned()))
        }
        _ => invalid(),
    }
}

pub fn resolve_url(cx: &Context, url: &str) -> String {
    match cx.base.get() {
        Some(base) if !url.is_empty() => base.join(url).map_or_else(|_| url.to_owned(), String::from),
        _ => url.to_owned(),
    }
}

pub fn write_url(dest: &mut String, url: &str) {
    dest.push_str("url(");
    write_string(dest, url);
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

impl<G: ToCss> ToCss for ImageOf<G> {
    fn to_css(&self, dest: &mut String) {
        match self {
            ImageOf::None => dest.push_str("none"),
            ImageOf::Url(url) => write_url(dest, url),
            ImageOf::Gradient(g) => g.to_css(dest),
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
        }
    }
}

impl super::ToResolved for ComputedImage {
    fn to_resolved(&self, cx: &super::ResolveContext, dest: &mut String) {
        match self {
            ImageOf::Gradient(gradient) => {
                let mut resolved = (**gradient).clone();
                for stop in &mut resolved.stops {
                    if let super::gradient::Stop::Color(color, _) = stop {
                        *color = super::color::ComputedColor::Absolute(color.resolve(cx.color));
                    }
                }
                resolved.to_css(dest);
            }
            other => other.to_css(dest),
        }
    }
}

pub type Images = super::background::List<Image>;
