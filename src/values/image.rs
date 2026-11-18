use cssparser::{Parser, Token};

use super::gradient::{ComputedGradient, Gradient};
use super::{Context, PResult, Parse, ToComputed, ToCss, invalid, write_string};

#[derive(Clone, PartialEq, Debug)]
pub enum ImageOf<G> {
    None,
    Url(String),
    Gradient(Box<G>),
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
        Ok(ImageOf::Gradient(Box::new(Gradient::parse(input)?)))
    }
}

impl<G: ToCss> ToCss for ImageOf<G> {
    fn to_css(&self, dest: &mut String) {
        match self {
            ImageOf::None => dest.push_str("none"),
            ImageOf::Url(url) => write_url(dest, url),
            ImageOf::Gradient(g) => g.to_css(dest),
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
