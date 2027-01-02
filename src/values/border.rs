use cssparser::Parser;

use super::length::{LengthPercentage, Range};
use super::{Context, PResult, Parse, ToComputed, ToCss, invalid, resolved_as_computed, write_number};

pub const THIN: f32 = 1.0;
pub const MEDIUM: f32 = 3.0;
pub const THICK: f32 = 5.0;

#[derive(Clone, PartialEq, Debug)]
pub enum LineWidth {
    Hairline,
    Thin,
    Medium,
    Thick,
    Length(LengthPercentage),
}

impl Parse for LineWidth {
    fn parse(input: &mut Parser) -> PResult<Self> {
        if let Ok(ident) = input.try_parse(|i| i.expect_ident().map(|s| s.to_ascii_lowercase())) {
            return Ok(match ident.as_str() {
                "hairline" => LineWidth::Hairline,
                "thin" => LineWidth::Thin,
                "medium" => LineWidth::Medium,
                "thick" => LineWidth::Thick,
                _ => return invalid(),
            });
        }
        Ok(LineWidth::Length(LengthPercentage::parse_with(input, Range::NonNegative, false)?))
    }
}

impl ToCss for LineWidth {
    fn to_css(&self, dest: &mut String) {
        match self {
            LineWidth::Hairline => dest.push_str("hairline"),
            LineWidth::Thin => dest.push_str("thin"),
            LineWidth::Medium => dest.push_str("medium"),
            LineWidth::Thick => dest.push_str("thick"),
            LineWidth::Length(l) => l.to_css(dest),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ComputedLineWidth(pub f32);

pub fn snap(px: f32, zoom: f32, dppx: f32) -> f32 {
    let dppx = if dppx > 0.0 { dppx } else { 1.0 };
    let device = px * zoom * dppx;
    if device <= 0.0 {
        return 0.0;
    }
    let whole = device.round();
    let noise = 8.0 * f32::EPSILON * device;
    let used = if device < 1.0 {
        1.0 / dppx
    } else if (device - whole).abs() <= noise {
        whole / dppx
    } else {
        device.floor() / dppx
    };
    let unzoomed = used / zoom;
    if unzoomed * zoom < used { unzoomed.next_up() } else { unzoomed }
}

impl ToComputed for LineWidth {
    type Computed = ComputedLineWidth;
    fn to_computed(&self, cx: &Context) -> ComputedLineWidth {
        let px = match self {
            LineWidth::Hairline => f32::MIN_POSITIVE,
            LineWidth::Thin => THIN,
            LineWidth::Medium => MEDIUM,
            LineWidth::Thick => THICK,
            LineWidth::Length(l) => l.compute(cx, Range::NonNegative).resolve(0.0),
        };
        ComputedLineWidth(super::finite(px).max(0.0))
    }
}

impl ToCss for ComputedLineWidth {
    fn to_css(&self, dest: &mut String) {
        write_number(dest, self.0);
        dest.push_str("px");
    }
}

resolved_as_computed!(ComputedLineWidth);
