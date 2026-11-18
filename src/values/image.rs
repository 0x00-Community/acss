use cssparser::{Parser, Token};

use super::{Context, PResult, Parse, ToComputed, ToCss, invalid, resolved_as_computed, write_string};

#[derive(Clone, PartialEq, Debug)]
pub enum Image {
    None,
    Url(String),
}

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

pub fn write_url(dest: &mut String, url: &str) {
    dest.push_str("url(");
    write_string(dest, url);
    dest.push(')');
}

impl Parse for Image {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
            return Ok(Image::None);
        }
        Ok(Image::Url(parse_url(input)?))
    }
}

impl ToCss for Image {
    fn to_css(&self, dest: &mut String) {
        match self {
            Image::None => dest.push_str("none"),
            Image::Url(url) => write_url(dest, url),
        }
    }
}

impl ToComputed for Image {
    type Computed = Image;
    fn to_computed(&self, _cx: &Context) -> Image {
        self.clone()
    }
}

resolved_as_computed!(Image);

pub type Images = super::background::List<Image>;
