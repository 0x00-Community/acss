use super::media::{length_px, media_context, parse_media_condition};
use crate::values::length::{LengthPercentage, Range};
use crate::values::{Device, PResult, invalid};
use cssparser::Parser;

enum Size {
    Auto,
    Length(LengthPercentage),
}

fn parse_size(input: &mut Parser) -> PResult<Size> {
    if input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
        input.expect_exhausted()?;
        return Ok(Size::Auto);
    }
    let length = LengthPercentage::parse_with(input, Range::NonNegative, false)?;
    input.expect_exhausted()?;
    match length {
        LengthPercentage::Calc(c) if c.has_random() || c.has_tree_counting() => invalid(),
        length => Ok(Size::Length(length)),
    }
}

pub(crate) fn source_size(sizes: &str, auto: Option<f32>, device: &Device) -> f32 {
    let cx = media_context(device);
    let mut parser = Parser::new(sizes);
    loop {
        let entry = parser.parse_until_before(cssparser::Delimiter::Comma, |input| {
            if let Ok(size) = input.try_parse(parse_size) {
                return Ok(Some(size));
            }
            let condition = parse_media_condition(input)?;
            let size = parse_size(input)?;
            Ok::<_, cssparser::ParseError<()>>(condition.holds(device).then_some(size))
        });
        match entry {
            Ok(Some(Size::Length(length))) => return length_px(&length, &cx).max(0.0) as f32,
            Ok(Some(Size::Auto)) if auto.is_some() => return auto.unwrap_or_default(),
            _ => {}
        }
        if parser.try_parse(|i| i.expect_comma()).is_err() {
            return device.width;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sizes(text: &str) -> f32 {
        source_size(text, Some(77.0), &Device { width: 1000.0, height: 500.0, ..Device::default() })
    }

    #[test]
    fn the_first_size_whose_condition_holds_counts() {
        assert_eq!(sizes(""), 1000.0);
        assert_eq!(sizes("300px"), 300.0);
        assert_eq!(sizes(" 0 "), 0.0);
        assert_eq!(sizes("(min-width: 2000px) 1px, (min-width: 900px) 50vw, 3px"), 500.0);
        assert_eq!(sizes("not (min-width: 900px) 1px, ((width > 1px) and (height: 500px)) or (print) calc(1em + 4px)"), 20.0);
        assert_eq!(sizes("(min-width: 900px) calc(10px - 20px), 5px"), 0.0);
        assert_eq!(sizes("100px, 200px"), 100.0);
    }

    #[test]
    fn a_size_that_is_none_is_passed_over() {
        for bad in ["50%", "-1px", "1", "all 1px", "foo(1px) 1px", "(min-width: 1px)", "1px 2px", "calc(50%)", "", "{}", "1px !important", "min(1px, 2)"] {
            assert_eq!(sizes(&format!("{bad}, 9px")), 9.0, "{bad}");
            assert_eq!(sizes(bad), 1000.0, "{bad}");
        }
        assert_eq!(sizes("(min-width: 1px), 9px,"), 9.0);
    }

    #[test]
    fn auto_is_the_width_the_host_gives() {
        assert_eq!(sizes("auto, 9px"), 77.0);
        assert_eq!(sizes("(max-width: 1px) auto, 9px"), 9.0);
        assert_eq!(source_size("auto, 9px", None, &Device::default()), 9.0);
    }
}
