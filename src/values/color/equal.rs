use cssparser::Parser;

use super::super::Parse;
use super::{AbsoluteColor, Color, MISSING_2, Space};

const CLOSE: f64 = 1e-5;

fn read(text: &str) -> Option<AbsoluteColor> {
    let mut parser = Parser::new(text);
    match parser.parse_entirely(Color::parse).ok()? {
        Color::Named(_, color) => Some(color),
        Color::Function(function) => function.absolute(None),
        _ => None,
    }
}

fn powerless(color: &AbsoluteColor) -> u8 {
    let limit = match color.space {
        Space::Lch => 0.0015,
        Space::Oklch => 0.000_004,
        _ => return 0,
    };
    if color.c1 <= limit { MISSING_2 } else { 0 }
}

fn near(a: &AbsoluteColor, b: &AbsoluteColor, missing: u8) -> bool {
    let pairs = [(a.c0, b.c0), (a.c1, b.c1), (a.c2, b.c2), (a.alpha, b.alpha)];
    pairs.into_iter().enumerate().all(|(i, (x, y))| missing & (1 << i) != 0 || (f64::from(x) - f64::from(y)).abs() <= CLOSE)
}

pub(crate) fn equivalent(a: &str, b: &str) -> bool {
    let (Some(a), Some(b)) = (read(a), read(b)) else { return false };
    if a.space == b.space {
        let (first, second) = (a.missing | powerless(&a), b.missing | powerless(&b));
        return first == second && near(&a, &b, first);
    }
    a.missing == 0 && b.missing == 0 && near(&a.to_space(Space::Oklab), &b.to_space(Space::Oklab), 0)
}

#[cfg(test)]
mod tests {
    use super::equivalent;

    #[test]
    fn colors_of_different_spaces_compare_by_what_they_are() {
        for same in ["#000", "color(srgb 0 0 0)", "color(display-p3 0 0 0)", "lab(0 0 0)", "oklch(0 0 0)", "color(xyz-d65 0 0 0)"] {
            assert!(equivalent("rgb(0, 0, 0)", same), "{same}");
        }
        for other in ["color(srgb none 0 0)", "oklab(0 none none)", "oklch(0 0 none)", "rgb(1, 0, 0)", "rgba(0, 0, 0, 0.5)", "red"] {
            assert!(!equivalent("rgb(0, 0, 0)", other), "{other}");
        }
    }

    #[test]
    fn a_hue_without_chroma_does_not_count() {
        assert!(equivalent("oklch(0.5 0 40)", "oklch(0.5 0 200)"));
        assert!(equivalent("lch(50 0.0015 30)", "lch(50 0.0015 200)"));
        assert!(!equivalent("lch(50 0.0016 30)", "lch(50 0.0016 200)"));
        assert!(!equivalent("oklch(0.5 0.2 40)", "oklch(0.5 0.2 200)"));
    }
}
