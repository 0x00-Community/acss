use cssparser::Parser;

use super::{Declaration, Form, LonghandId, ShorthandId, parse_longhand_value};
use crate::values::{PResult, invalid};

const SYSTEM_FONTS: &[&str] = &["caption", "icon", "menu", "message-box", "small-caption", "status-bar"];

pub(crate) fn value(id: LonghandId, text: &str) -> PResult<Declaration> {
    let mut p = Parser::new(text);
    p.parse_entirely(|p| parse_longhand_value(id, p))
}

fn parse_font(input: &mut Parser) -> PResult<Vec<Declaration>> {
    use LonghandId as L;
    if let Ok(system) = input.try_parse(|i| {
        let ident = i.expect_ident()?.to_ascii_lowercase();
        i.expect_exhausted()?;
        if SYSTEM_FONTS.contains(&ident.as_str()) { Ok(ident) } else { invalid() }
    }) {
        let size = if system == "small-caption" { "11px" } else { "13.3333px" };
        return Ok(vec![
            value(L::FontStyle, "normal")?,
            value(L::FontVariantCaps, "normal")?,
            value(L::FontWeight, "normal")?,
            value(L::FontWidth, "normal")?,
            value(L::FontSize, size)?,
            value(L::LineHeight, "normal")?,
            value(L::FontFamily, "system-ui")?,
        ]);
    }
    let mut style = None;
    let mut caps = None;
    let mut weight = None;
    let mut width = None;
    let mut normals = 0;
    for _ in 0..4 {
        if input.try_parse(|i| i.expect_ident_matching("normal")).is_ok() {
            normals += 1;
            continue;
        }
        if style.is_none()
            && let Ok(d) = input.try_parse(|i| parse_longhand_value(L::FontStyle, i))
        {
            style = Some(d);
            continue;
        }
        if caps.is_none() && input.try_parse(|i| i.expect_ident_matching("small-caps")).is_ok() {
            caps = Some(value(L::FontVariantCaps, "small-caps")?);
            continue;
        }
        if weight.is_none()
            && let Ok(d) = input.try_parse(|i| parse_longhand_value(L::FontWeight, i))
        {
            weight = Some(d);
            continue;
        }
        if width.is_none()
            && let Ok(d) = input.try_parse(|i| {
                let ident = i.expect_ident()?.to_ascii_lowercase();
                if crate::values::font::WIDTH_KEYWORDS.iter().any(|(k, _)| *k == ident) { value(L::FontWidth, &ident) } else { invalid() }
            })
        {
            width = Some(d);
            continue;
        }
        break;
    }
    let _ = normals;
    let size = parse_longhand_value(L::FontSize, input)?;
    let line_height =
        if input.try_parse(|i| i.expect_delim('/')).is_ok() { parse_longhand_value(L::LineHeight, input)? } else { value(L::LineHeight, "normal")? };
    let family = parse_longhand_value(L::FontFamily, input)?;
    input.expect_exhausted()?;
    let main = vec![
        match style {
            Some(d) => d,
            None => value(L::FontStyle, "normal")?,
        },
        match caps {
            Some(d) => d,
            None => value(L::FontVariantCaps, "normal")?,
        },
        match weight {
            Some(d) => d,
            None => value(L::FontWeight, "normal")?,
        },
        match width {
            Some(d) => d,
            None => value(L::FontWidth, "normal")?,
        },
        size,
        line_height,
        family,
    ];
    Ok(main)
}

fn parse_font_variant(input: &mut Parser, longhands: &[LonghandId]) -> PResult<Vec<Declaration>> {
    let keyword = input.try_parse(|i| {
        let ident = i.expect_ident()?.to_ascii_lowercase();
        i.expect_exhausted()?;
        if matches!(ident.as_str(), "normal" | "none") { Ok(ident) } else { invalid() }
    });
    if let Ok(keyword) = keyword {
        return longhands.iter().enumerate().map(|(i, long)| value(*long, if i == 0 { keyword.as_str() } else { "normal" })).collect();
    }
    let mut found: Vec<Option<Declaration>> = vec![None; longhands.len()];
    let mut any = false;
    for _ in 0..longhands.len() {
        let keyword = input.try_parse(|i| {
            let ident = i.expect_ident()?.to_ascii_lowercase();
            if matches!(ident.as_str(), "normal" | "none") { Ok(()) } else { invalid() }
        });
        if keyword.is_ok() {
            return invalid();
        }
        let mut progressed = false;
        for (slot, long) in found.iter_mut().zip(longhands) {
            if slot.is_none()
                && let Ok(d) = input.try_parse(|i| parse_longhand_value(*long, i))
            {
                *slot = Some(d);
                progressed = true;
                break;
            }
        }
        if !progressed {
            break;
        }
        any = true;
    }
    input.expect_exhausted()?;
    if !any {
        return invalid();
    }
    found
        .into_iter()
        .zip(longhands)
        .map(|(d, long)| match d {
            Some(d) => Ok(d),
            None => value(*long, long.initial_css()),
        })
        .collect()
}

fn parse_line(input: &mut Parser, longhands: &[LonghandId]) -> PResult<Vec<Declaration>> {
    let [w, s, c] = longhands else { return invalid() };
    let (mut width, mut style, mut color) = (None, None, None);
    for _ in 0..3 {
        if width.is_none()
            && let Ok(d) = input.try_parse(|i| parse_longhand_value(*w, i))
        {
            width = Some(d);
            continue;
        }
        if style.is_none()
            && let Ok(d) = input.try_parse(|i| parse_longhand_value(*s, i))
        {
            style = Some(d);
            continue;
        }
        if color.is_none()
            && let Ok(d) = input.try_parse(|i| parse_longhand_value(*c, i))
        {
            color = Some(d);
            continue;
        }
        break;
    }
    input.expect_exhausted()?;
    if width.is_none() && style.is_none() && color.is_none() {
        return invalid();
    }
    Ok(vec![
        match width {
            Some(d) => d,
            None => value(*w, w.initial_css())?,
        },
        match style {
            Some(d) => d,
            None => value(*s, s.initial_css())?,
        },
        match color {
            Some(d) => d,
            None => value(*c, c.initial_css())?,
        },
    ])
}

fn any_order(input: &mut Parser, longhands: &[LonghandId]) -> PResult<Vec<Declaration>> {
    let mut found: Vec<Option<Declaration>> = vec![None; longhands.len()];
    let mut any = false;
    for _ in 0..longhands.len() {
        let mut progressed = false;
        for (slot, long) in found.iter_mut().zip(longhands) {
            if slot.is_none()
                && let Ok(d) = input.try_parse(|i| parse_longhand_value(*long, i))
            {
                *slot = Some(d);
                progressed = true;
                break;
            }
        }
        if !progressed {
            break;
        }
        any = true;
    }
    if !any {
        return invalid();
    }
    found
        .into_iter()
        .zip(longhands)
        .map(|(d, long)| match d {
            Some(d) => Ok(d),
            None => value(*long, long.initial_css()),
        })
        .collect()
}

fn parse_any_order(input: &mut Parser, longhands: &[LonghandId]) -> PResult<Vec<Declaration>> {
    let out = any_order(input, longhands)?;
    input.expect_exhausted()?;
    Ok(out)
}

fn parse_border_image(input: &mut Parser, longhands: &[LonghandId]) -> PResult<Vec<Declaration>> {
    Ok(border_image_parts(input, longhands)?.0)
}

fn parse_webkit_border_image(input: &mut Parser, longhands: &[LonghandId]) -> PResult<Vec<Declaration>> {
    let (mut out, slice_given) = border_image_parts(input, longhands)?;
    if slice_given {
        for d in &mut out {
            if let Declaration::BorderImageSlice(slice) = d {
                slice.fill = true;
            }
        }
    }
    Ok(out)
}

fn border_image_parts(input: &mut Parser, longhands: &[LonghandId]) -> PResult<(Vec<Declaration>, bool)> {
    let (source, slice, width, outset, repeat, mode) = match longhands {
        [source, slice, width, outset, repeat] => (source, slice, width, outset, repeat, None),
        [source, slice, width, outset, repeat, mode] => (source, slice, width, outset, repeat, Some(mode)),
        _ => return invalid(),
    };
    let (mut s, mut sl, mut w, mut o, mut r, mut m) = (None, None, None, None, None, None);
    for _ in 0..4 {
        if s.is_none()
            && let Ok(d) = input.try_parse(|i| parse_longhand_value(*source, i))
        {
            s = Some(d);
            continue;
        }
        if sl.is_none()
            && let Ok(d) = input.try_parse(|i| parse_longhand_value(*slice, i))
        {
            sl = Some(d);
            if input.try_parse(|i| i.expect_delim('/')).is_ok() {
                w = input.try_parse(|i| parse_longhand_value(*width, i)).ok();
                if input.try_parse(|i| i.expect_delim('/')).is_ok() {
                    o = Some(parse_longhand_value(*outset, input)?);
                } else if w.is_none() {
                    return invalid();
                }
            }
            continue;
        }
        if r.is_none()
            && let Ok(d) = input.try_parse(|i| parse_longhand_value(*repeat, i))
        {
            r = Some(d);
            continue;
        }
        if let Some(mode) = mode
            && m.is_none()
            && let Ok(d) = input.try_parse(|i| parse_longhand_value(*mode, i))
        {
            m = Some(d);
            continue;
        }
        break;
    }
    input.expect_exhausted()?;
    if s.is_none() && sl.is_none() && r.is_none() && m.is_none() {
        return invalid();
    }
    let slice_given = sl.is_some();
    let mut parts = vec![(s, source), (sl, slice), (w, width), (o, outset), (r, repeat)];
    if let Some(mode) = mode {
        parts.push((m, mode));
    }
    let out = parts
        .into_iter()
        .map(|(found, long)| match found {
            Some(d) => Ok(d),
            None => value(*long, long.initial_css()),
        })
        .collect::<PResult<Vec<Declaration>>>()?;
    Ok((out, slice_given))
}

fn parse_offset(input: &mut Parser, longhands: &[LonghandId]) -> PResult<Vec<Declaration>> {
    let [path, distance, rotate, anchor, position] = longhands else { return invalid() };
    let p = input.try_parse(|i| parse_longhand_value(*position, i)).ok();
    let shape = input.try_parse(|i| parse_longhand_value(*path, i)).ok();
    if p.is_none() && shape.is_none() {
        return invalid();
    }
    let (mut d, mut r) = (None, None);
    if shape.is_some() {
        for _ in 0..2 {
            if d.is_none()
                && let Ok(v) = input.try_parse(|i| parse_longhand_value(*distance, i))
            {
                d = Some(v);
                continue;
            }
            if r.is_none()
                && let Ok(v) = input.try_parse(|i| parse_longhand_value(*rotate, i))
            {
                r = Some(v);
                continue;
            }
            break;
        }
    }
    let a = if input.try_parse(|i| i.expect_delim('/')).is_ok() { Some(parse_longhand_value(*anchor, input)?) } else { None };
    input.expect_exhausted()?;
    [(shape, path), (d, distance), (r, rotate), (a, anchor), (p, position)]
        .into_iter()
        .map(|(found, long)| match found {
            Some(v) => Ok(v),
            None => value(*long, long.initial_css()),
        })
        .collect()
}

fn parse_columns(input: &mut Parser, longhands: &[LonghandId]) -> PResult<Vec<Declaration>> {
    let [width, count, height] = longhands else { return invalid() };
    let (mut w, mut c, mut autos) = (None, None, 0u8);
    for _ in 0..2 {
        if input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
            autos = autos.saturating_add(1);
            continue;
        }
        if w.is_none()
            && let Ok(d) = input.try_parse(|i| parse_longhand_value(*width, i))
        {
            w = Some(d);
            continue;
        }
        if c.is_none()
            && let Ok(d) = input.try_parse(|i| parse_longhand_value(*count, i))
        {
            c = Some(d);
            continue;
        }
        break;
    }
    if autos == 0 && w.is_none() && c.is_none() {
        return invalid();
    }
    let mut out = Vec::with_capacity(3);
    for (found, long) in [(w, width), (c, count)] {
        out.push(match found {
            Some(d) => d,
            None => value(*long, long.initial_css())?,
        });
    }
    if input.try_parse(|i| i.expect_delim('/')).is_ok() {
        out.push(parse_longhand_value(*height, input)?);
    } else {
        out.push(value(*height, height.initial_css())?);
    }
    input.expect_exhausted()?;
    Ok(out)
}

fn any_order_text(texts: &[String], initial: impl Fn(usize) -> &'static str) -> String {
    let parts: Vec<&str> = texts.iter().enumerate().filter(|(i, t)| t.as_str() != initial(*i)).map(|(_, t)| t.as_str()).collect();
    if parts.is_empty() { initial(0).to_owned() } else { parts.join(" ") }
}

fn parse_flex(input: &mut Parser) -> PResult<Vec<Declaration>> {
    use LonghandId as L;
    if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
        input.expect_exhausted()?;
        return Ok(vec![value(L::FlexGrow, "0")?, value(L::FlexShrink, "0")?, value(L::FlexBasis, "auto")?]);
    }
    let mut grow = None;
    let mut shrink = None;
    let mut basis = None;
    for _ in 0..2 {
        if grow.is_none()
            && let Ok(g) = input.try_parse(|i| parse_longhand_value(L::FlexGrow, i))
        {
            grow = Some(g);
            shrink = input.try_parse(|i| parse_longhand_value(L::FlexShrink, i)).ok();
            continue;
        }
        if basis.is_none()
            && let Ok(b) = input.try_parse(|i| parse_longhand_value(L::FlexBasis, i))
        {
            basis = Some(b);
            continue;
        }
        break;
    }
    input.expect_exhausted()?;
    if grow.is_none() && basis.is_none() {
        return invalid();
    }
    let basis_default = if grow.is_some() { "0%" } else { "auto" };
    Ok(vec![
        match grow {
            Some(g) => g,
            None => value(L::FlexGrow, "1")?,
        },
        match shrink {
            Some(s) => s,
            None => value(L::FlexShrink, "1")?,
        },
        match basis {
            Some(b) => b,
            None => value(L::FlexBasis, basis_default)?,
        },
    ])
}

fn parse_vertical_align(input: &mut Parser) -> PResult<Vec<Declaration>> {
    use LonghandId as L;
    let (mut source, mut alignment, mut shift) = (None, None, None);
    for _ in 0..3 {
        if source.is_none()
            && let Ok(d) = input.try_parse(|i| {
                let d = parse_longhand_value(L::BaselineSource, i)?;
                let mut text = String::new();
                d.value_css(&mut text);
                if text == "auto" { invalid() } else { Ok(d) }
            })
        {
            source = Some(d);
            continue;
        }
        if alignment.is_none()
            && let Ok(d) = input.try_parse(|i| parse_longhand_value(L::AlignmentBaseline, i))
        {
            alignment = Some(d);
            continue;
        }
        if shift.is_none()
            && let Ok(d) = input.try_parse(|i| parse_longhand_value(L::BaselineShift, i))
        {
            shift = Some(d);
            continue;
        }
        break;
    }
    input.expect_exhausted()?;
    if source.is_none() && alignment.is_none() && shift.is_none() {
        return invalid();
    }
    Ok(vec![
        match source {
            Some(d) => d,
            None => value(L::BaselineSource, "auto")?,
        },
        match alignment {
            Some(d) => d,
            None => value(L::AlignmentBaseline, "baseline")?,
        },
        match shift {
            Some(d) => d,
            None => value(L::BaselineShift, "0")?,
        },
    ])
}

fn parse_grid_lines(input: &mut Parser, longhands: &[LonghandId]) -> PResult<Vec<Declaration>> {
    use crate::values::Parse;
    use crate::values::grid::GridLine;
    let mut lines = vec![GridLine::parse(input)?];
    while lines.len() < longhands.len() && input.try_parse(|i| i.expect_delim('/')).is_ok() {
        lines.push(GridLine::parse(input)?);
    }
    input.expect_exhausted()?;
    let implied = |of: usize, lines: &[GridLine]| lines.get(of).map(GridLine::implied_end);
    while lines.len() < longhands.len() {
        let from = match (longhands.len(), lines.len()) {
            (4, 1) | (4, 2) => 0,
            (4, 3) => 1,
            _ => 0,
        };
        match implied(from, &lines) {
            Some(line) => lines.push(line),
            None => return invalid(),
        }
    }
    let mut out = Vec::with_capacity(lines.len());
    for (line, long) in lines.into_iter().zip(longhands) {
        match Declaration::GridRowStart(line).retarget(*long) {
            Some(d) => out.push(d),
            None => return invalid(),
        }
    }
    Ok(out)
}

fn join_grid_lines(texts: &[String]) -> String {
    let implied = |from: &str| {
        use crate::values::grid::GridLine;
        use crate::values::{Parse, ToCss};
        let mut p = Parser::new(from);
        p.parse_entirely(GridLine::parse).map_or_else(|_| "auto".to_owned(), |line| line.implied_end().css())
    };
    let mut keep = texts.len();
    while keep > 1 {
        let from = match (texts.len(), keep) {
            (4, 4) => 1,
            _ => 0,
        };
        let (Some(last), Some(source)) = (texts.get(keep - 1), texts.get(from)) else { break };
        if *last != implied(source) {
            break;
        }
        keep -= 1;
    }
    texts.iter().take(keep).cloned().collect::<Vec<_>>().join(" / ")
}

fn parse_flex_flow(input: &mut Parser) -> PResult<Vec<Declaration>> {
    use LonghandId as L;
    let (mut direction, mut wrap) = (None, None);
    for _ in 0..2 {
        if direction.is_none()
            && let Ok(d) = input.try_parse(|i| parse_longhand_value(L::FlexDirection, i))
        {
            direction = Some(d);
            continue;
        }
        if wrap.is_none()
            && let Ok(w) = input.try_parse(|i| parse_longhand_value(L::FlexWrap, i))
        {
            wrap = Some(w);
            continue;
        }
        break;
    }
    input.expect_exhausted()?;
    if direction.is_none() && wrap.is_none() {
        return invalid();
    }
    Ok(vec![
        match direction {
            Some(d) => d,
            None => value(L::FlexDirection, "row")?,
        },
        match wrap {
            Some(w) => w,
            None => value(L::FlexWrap, "nowrap")?,
        },
    ])
}

fn parse_place(input: &mut Parser, longhands: &[LonghandId]) -> PResult<Vec<Declaration>> {
    let [align, justify] = longhands else { return invalid() };
    let start = input.position();
    let first = parse_longhand_value(*align, input)?;
    let first_text = super::custom::trim_css(input.slice_from(start)).to_owned();
    if !input.is_exhausted() {
        let second = parse_longhand_value(*justify, input)?;
        input.expect_exhausted()?;
        return Ok(vec![first, second]);
    }
    let second = match value(*justify, &first_text) {
        Ok(d) => d,
        Err(_) if *justify == LonghandId::JustifyContent => value(*justify, "start")?,
        Err(e) => return Err(e),
    };
    Ok(vec![first, second])
}

const WHITE_SPACE: &[(&str, &str, &str)] = &[
    ("normal", "collapse", "wrap"),
    ("pre", "preserve", "nowrap"),
    ("nowrap", "collapse", "nowrap"),
    ("pre-wrap", "preserve", "wrap"),
    ("break-spaces", "break-spaces", "wrap"),
    ("pre-line", "preserve-breaks", "wrap"),
];

fn parse_white_space(input: &mut Parser) -> PResult<Vec<Declaration>> {
    use LonghandId as L;
    if let Ok((collapse, wrap)) = input.try_parse(|i| {
        let word = i.expect_ident()?.to_ascii_lowercase();
        i.expect_exhausted()?;
        match WHITE_SPACE.iter().find(|(k, _, _)| *k == word) {
            Some((_, c, w)) => Ok((*c, *w)),
            None => invalid(),
        }
    }) {
        return Ok(vec![value(L::WhiteSpaceCollapse, collapse)?, value(L::TextWrapMode, wrap)?, value(L::WhiteSpaceTrim, "none")?]);
    }
    let (mut collapse, mut wrap) = (None, None);
    let mut trim: Vec<&'static str> = Vec::new();
    let mut trim_none = false;
    for _ in 0..5 {
        if collapse.is_none()
            && let Ok(d) = input.try_parse(|i| parse_longhand_value(L::WhiteSpaceCollapse, i))
        {
            collapse = Some(d);
            continue;
        }
        if wrap.is_none()
            && let Ok(d) = input.try_parse(|i| parse_longhand_value(L::TextWrapMode, i))
        {
            wrap = Some(d);
            continue;
        }
        let word = input.try_parse(|i| {
            let word = i.expect_ident()?.to_ascii_lowercase();
            ["discard-before", "discard-after", "discard-inner", "none"].into_iter().find(|k| *k == word).map_or_else(invalid, Ok)
        });
        match word {
            Ok("none") if trim.is_empty() && !trim_none => trim_none = true,
            Ok(w) if w != "none" && !trim_none && !trim.contains(&w) => trim.push(w),
            Ok(_) => return invalid(),
            Err(_) => break,
        }
    }
    input.expect_exhausted()?;
    if collapse.is_none() && wrap.is_none() && trim.is_empty() && !trim_none {
        return invalid();
    }
    let trim = if trim.is_empty() { "none".to_owned() } else { trim.join(" ") };
    Ok(vec![
        match collapse {
            Some(d) => d,
            None => value(L::WhiteSpaceCollapse, "collapse")?,
        },
        match wrap {
            Some(d) => d,
            None => value(L::TextWrapMode, "wrap")?,
        },
        value(L::WhiteSpaceTrim, &trim)?,
    ])
}

impl ShorthandId {
    pub fn sets(self) -> &'static [LonghandId] {
        let all = self.longhands();
        all.get(..all.len().saturating_sub(self.reset_count())).unwrap_or(all)
    }

    pub fn resets(self) -> &'static [LonghandId] {
        let all = self.longhands();
        all.get(all.len().saturating_sub(self.reset_count())..).unwrap_or_default()
    }
}

pub fn parse(id: ShorthandId, input: &mut Parser) -> PResult<Vec<Declaration>> {
    let mut out = parse_sets(id, id.sets(), input)?;
    for long in id.resets() {
        out.push(value(*long, long.initial_css())?);
    }
    Ok(out)
}

fn parse_sets(id: ShorthandId, longhands: &'static [LonghandId], input: &mut Parser) -> PResult<Vec<Declaration>> {
    match id.form() {
        Form::WhiteSpace => return parse_white_space(input),
        Form::Background => return super::background::parse_background(input),
        Form::BgPosition => return super::background::parse_position(input),
        Form::Mask => return super::mask::parse_mask(input),
        Form::MaskPosition => return super::mask::parse_mask_position(input),
        Form::ListStyle => return super::list::parse_list_style(input),
        Form::TextDecoration => return super::decoration::parse_text_decoration(input),
        Form::BorderRadius => return super::decoration::parse_border_radius(input),
        Form::Flex => return parse_flex(input),
        Form::FlexFlow => return parse_flex_flow(input),
        Form::GridLines => return parse_grid_lines(input, longhands),
        Form::VerticalAlign => return parse_vertical_align(input),
        Form::Transition => return super::animation::parse_transition(input),
        Form::Animation => return super::animation::parse_animation(input),
        Form::Place => return parse_place(input, longhands),
        Form::Font => return parse_font(input),
        Form::FontVariant => return parse_font_variant(input, longhands),
        Form::BorderImage => return parse_border_image(input, longhands),
        Form::WebkitBorderImage => return parse_webkit_border_image(input, longhands),
        Form::Offset => return parse_offset(input, longhands),
        Form::Container => {
            let [name, kind] = longhands else { return invalid() };
            let names = parse_longhand_value(*name, input)?;
            let kind = if input.try_parse(|i| i.expect_delim('/')).is_ok() { parse_longhand_value(*kind, input)? } else { value(*kind, kind.initial_css())? };
            input.expect_exhausted()?;
            return Ok(vec![names, kind]);
        }
        Form::GridTemplate => return super::grid::parse_grid_template(input, longhands),
        Form::Grid => return super::grid::parse_grid(input, longhands),
        Form::GridLanes => return super::grid::parse_grid_lanes(input, longhands),
        Form::Line => return parse_line(input, longhands),
        Form::AnyOrder | Form::AnyOrderShort => return parse_any_order(input, longhands),
        Form::Columns => return parse_columns(input, longhands),
        Form::FontSynthesis => return parse_font_synthesis(input, longhands),
        Form::LegacyBreak => return parse_legacy_break(input, id),
        Form::AnimationRange => return parse_animation_range(input),
        Form::Timeline => return parse_timeline(input, id == ShorthandId::ViewTimeline),
        Form::GapRule => return super::gaps::parse_gap_rule(input, longhands),
        Form::Inset => return super::gaps::parse_inset(input, longhands),
        Form::TextSpacing => return parse_text_spacing(input),
        Form::TextBox => return parse_text_box(input),
        Form::LineClamp => return parse_line_clamp(input, false),
        Form::WebkitLineClamp => return parse_line_clamp(input, true),
        Form::SideRadius => return super::decoration::parse_side_radius(input, longhands),
        Form::Corner => return super::decoration::parse_corner(id, input, longhands),
        Form::PositionTry => {
            let [order, fallbacks] = longhands else { return invalid() };
            let order = match input.try_parse(|i| parse_longhand_value(*order, i)) {
                Ok(d) => d,
                Err(_) => value(*order, order.initial_css())?,
            };
            let fallbacks = parse_longhand_value(*fallbacks, input)?;
            input.expect_exhausted()?;
            return Ok(vec![order, fallbacks]);
        }
        Form::LineRepeat => {
            let first: Vec<LonghandId> = longhands.iter().take(3).copied().collect();
            let line = parse_line(input, &first)?;
            let mut out = Vec::with_capacity(longhands.len());
            for (i, long) in longhands.iter().enumerate() {
                match line.get(i % 3).cloned().and_then(|d| d.retarget(*long)) {
                    Some(d) => out.push(d),
                    None => return invalid(),
                }
            }
            return Ok(out);
        }
        _ => {}
    }
    let Some(first) = longhands.first().copied() else { return invalid() };
    let max = match id.form() {
        Form::FourSides => 4,
        Form::Pair | Form::PairRepeat => 2,
        Form::Same => 1,
        Form::All
        | Form::Font
        | Form::Line
        | Form::LineRepeat
        | Form::Flex
        | Form::FlexFlow
        | Form::GridLines
        | Form::VerticalAlign
        | Form::Transition
        | Form::Animation
        | Form::Place
        | Form::WhiteSpace
        | Form::BgPosition
        | Form::Mask
        | Form::MaskPosition
        | Form::Background
        | Form::ListStyle
        | Form::TextDecoration
        | Form::AnyOrder
        | Form::AnyOrderShort
        | Form::Offset
        | Form::Container
        | Form::BorderImage
        | Form::WebkitBorderImage
        | Form::GridTemplate
        | Form::Grid
        | Form::GridLanes
        | Form::FontVariant
        | Form::Columns
        | Form::FontSynthesis
        | Form::LegacyBreak
        | Form::AnimationRange
        | Form::Timeline
        | Form::GapRule
        | Form::Inset
        | Form::TextSpacing
        | Form::TextBox
        | Form::LineClamp
        | Form::WebkitLineClamp
        | Form::SideRadius
        | Form::Corner
        | Form::PositionTry
        | Form::BorderRadius => {
            return invalid();
        }
    };
    let mut values = Vec::with_capacity(max);
    while values.len() < max {
        match input.try_parse(|i| parse_longhand_value(first, i)) {
            Ok(v) => values.push(v),
            Err(_) => break,
        }
    }
    input.expect_exhausted()?;
    let same = vec![0; longhands.len()];
    let order: &[usize] = match (id.form(), values.len()) {
        (Form::Same, 1) => &same,
        (Form::FourSides, 1) => &[0, 0, 0, 0],
        (Form::FourSides, 2) => &[0, 1, 0, 1],
        (Form::FourSides, 3) => &[0, 1, 2, 1],
        (Form::FourSides, 4) => &[0, 1, 2, 3],
        (Form::Pair, 1) => &[0, 0],
        (Form::Pair, 2) => &[0, 1],
        (Form::PairRepeat, 1) => &[0, 0, 0, 0],
        (Form::PairRepeat, 2) => &[0, 1, 0, 1],
        _ => return invalid(),
    };
    let mut out = Vec::with_capacity(order.len());
    for (i, long) in order.iter().zip(longhands.iter()) {
        match values.get(*i).cloned().and_then(|v| v.retarget(*long)) {
            Some(d) => out.push(d),
            None => return invalid(),
        }
    }
    Ok(out)
}

pub fn serialize(id: ShorthandId, decls: &[&Declaration]) -> String {
    let wides: Vec<_> = decls.iter().filter_map(|d| if let Declaration::Wide(_, w) = d { Some(*w) } else { None }).collect();
    if !wides.is_empty() {
        let all_same = wides.len() == decls.len() && wides.windows(2).all(|w| matches!(w, [a, b] if a == b));
        return if all_same { wides.first().map(|w| w.name().to_owned()).unwrap_or_default() } else { String::new() };
    }
    let unparsed: Vec<_> = decls.iter().filter_map(|d| if let Declaration::Unparsed(_, u) = d { Some(u) } else { None }).collect();
    if !unparsed.is_empty() {
        let all_same = unparsed.len() == decls.len()
            && unparsed.windows(2).all(|w| matches!(w, [a, b] if std::sync::Arc::ptr_eq(a, b) || a == b))
            && unparsed.first().is_some_and(|u| u.shorthand == Some(id));
        return if all_same { unparsed.first().map(|u| u.css.clone()).unwrap_or_default() } else { String::new() };
    }
    let texts: Vec<String> = decls
        .iter()
        .map(|d| {
            let mut s = String::new();
            d.value_css(&mut s);
            s
        })
        .collect();
    join(id, &texts)
}

pub fn join(id: ShorthandId, texts: &[String]) -> String {
    match set_texts(id, texts) {
        Some(texts) => join_sets(id, texts),
        None => String::new(),
    }
}

pub fn join_computed(id: ShorthandId, texts: &[String], current_color: &str) -> String {
    let Some(texts) = set_texts(id, texts) else { return String::new() };
    let even;
    let texts = match (id.form(), texts) {
        (Form::Animation | Form::Background, [lists @ .., last]) => {
            even = lists_of_one_length(lists, id.form() == Form::Background).into_iter().chain([last.clone()]).collect::<Vec<_>>();
            even.as_slice()
        }
        (Form::Transition | Form::Mask, lists) => {
            even = lists_of_one_length(lists, false);
            even.as_slice()
        }
        _ => texts,
    };
    match id.form() {
        Form::TextDecoration => super::decoration::join_text_decoration(texts, Some(current_color)),
        Form::Animation => super::animation::join_animation(texts, true),
        Form::WebkitBorderImage => match texts {
            [source, ..] if source == "none" => source.clone(),
            [source, slice, width, outset, repeat] => format!("{source} {slice} / {width} / {outset} {repeat}"),
            _ => String::new(),
        },
        Form::Background => super::background::join_computed_background(texts),
        Form::Line | Form::FlexFlow => texts.join(" "),
        Form::LineRepeat if texts.chunks(3).all(|side| Some(side) == texts.get(0..3)) => texts.get(0..3).unwrap_or_default().join(" "),
        _ => join_sets(id, texts),
    }
}

fn lists_of_one_length(lists: &[String], longest: bool) -> Vec<String> {
    let split: Vec<Vec<String>> = lists.iter().map(|list| crate::values::background::split_top_level(list)).collect();
    let mut lengths = split.iter().map(Vec::len);
    let first = lengths.next().unwrap_or(0);
    let length = if longest { lengths.fold(first, usize::max) } else { first };
    if split.iter().all(|list| list.len() == length) {
        return lists.to_vec();
    }
    split.iter().map(|list| list.iter().map(String::as_str).cycle().take(length).collect::<Vec<_>>().join(", ")).collect()
}

fn set_texts(id: ShorthandId, texts: &[String]) -> Option<&[String]> {
    let (texts, resets) = texts.split_at(id.sets().len().min(texts.len()));
    let initial = resets.len() == id.resets().len() && resets.iter().zip(id.resets()).all(|(t, l)| t == l.initial_css());
    initial.then_some(texts)
}

fn join_sets(id: ShorthandId, texts: &[String]) -> String {
    let initial = |i: usize| id.longhands().get(i).map_or("", |l| l.initial_css());
    match (id.form(), texts) {
        (Form::BgPosition | Form::MaskPosition, [x, y]) => super::background::join_position(x, y),
        (Form::Background, texts) => super::background::join_background(texts),
        (Form::Mask, texts) => super::mask::join_mask(texts),
        (Form::ListStyle, [position, image, kind]) => super::list::join_list_style(position, image, kind),
        (Form::TextDecoration, texts) => super::decoration::join_text_decoration(texts, None),
        (Form::BorderRadius, texts) => super::decoration::join_border_radius(texts),
        (Form::FourSides, [t, r, b, l]) => {
            if r == l {
                if t == b { if t == r { t.clone() } else { format!("{t} {r}") } } else { format!("{t} {r} {b}") }
            } else {
                format!("{t} {r} {b} {l}")
            }
        }
        (Form::Same, texts) => match texts.split_first() {
            Some((first, rest)) if rest.iter().all(|t| t == first) => first.clone(),
            _ => String::new(),
        },
        (Form::Pair, [a, b]) => {
            if a == b {
                a.clone()
            } else {
                format!("{a} {b}")
            }
        }
        (Form::Line, [width, style, color]) => line_text([width, style, color], [initial(0), initial(1), initial(2)]),
        (Form::GapRule, texts) => super::gaps::join_gap_rule(texts, [initial(0), initial(1), initial(2)]),
        (Form::Inset, texts) => super::gaps::join_inset(texts),
        (Form::PairRepeat, [a, b, c, d]) if a == c && b == d => {
            if a == b {
                a.clone()
            } else {
                format!("{a} {b}")
            }
        }
        (Form::AnyOrder, texts) => {
            let parts: Vec<&str> = texts.iter().enumerate().filter(|(i, t)| *i == 0 || t.as_str() != initial(*i)).map(|(_, t)| t.as_str()).collect();
            parts.join(" ")
        }
        (Form::Columns, [width, count, height]) => {
            let main = any_order_text(&[width.clone(), count.clone()], initial);
            if height == initial(2) { main } else { format!("{main} / {height}") }
        }
        (Form::Flex, [grow, shrink, basis]) => format!("{grow} {shrink} {basis}"),
        (Form::Transition, texts) => super::animation::join_transition(texts),
        (Form::Animation, texts) => super::animation::join_animation(texts, false),
        (Form::VerticalAlign, [source, alignment, shift]) => {
            let parts: Vec<&str> = [(source.as_str(), "auto"), (alignment.as_str(), "baseline"), (shift.as_str(), "0px")]
                .iter()
                .filter(|(t, i)| t != i)
                .map(|(t, _)| *t)
                .collect();
            if parts.is_empty() { "baseline".to_owned() } else { parts.join(" ") }
        }
        (Form::GridLines, texts) => join_grid_lines(texts),
        (Form::FlexFlow, [direction, wrap]) => {
            let parts: Vec<&str> = [(direction.as_str(), "row"), (wrap.as_str(), "nowrap")].iter().filter(|(t, i)| t != i).map(|(t, _)| *t).collect();
            if parts.is_empty() { "row".to_owned() } else { parts.join(" ") }
        }
        (Form::WhiteSpace, [collapse, wrap, trim]) => match WHITE_SPACE.iter().find(|(_, c, w)| c == collapse && w == wrap) {
            Some((k, _, _)) if trim == "none" => (*k).to_owned(),
            _ => {
                let parts: Vec<&str> = [(collapse.as_str(), "collapse"), (wrap.as_str(), "wrap"), (trim.as_str(), "none")]
                    .iter()
                    .filter(|(t, i)| t != i)
                    .map(|(t, _)| *t)
                    .collect();
                parts.join(" ")
            }
        },
        (Form::Place, [align, justify]) => {
            if align == justify {
                align.clone()
            } else {
                format!("{align} {justify}")
            }
        }
        (Form::LineRepeat, texts) if !texts.is_empty() && texts.len() % 3 == 0 => {
            let first = texts.get(0..3).unwrap_or_default();
            if texts.chunks(3).any(|c| c != first) {
                return String::new();
            }
            match first {
                [w, s, c] => line_text([w, s, c], [initial(0), initial(1), initial(2)]),
                _ => String::new(),
            }
        }
        (Form::BorderImage | Form::WebkitBorderImage, [source, slice, width, outset, repeat, mode @ ..]) => {
            let mut parts: Vec<String> = Vec::new();
            if source != initial(0) {
                parts.push(source.clone());
            }
            let (plain_width, plain_outset) = (width == initial(2), outset == initial(3));
            if !plain_outset && plain_width {
                parts.push(format!("{slice} / / {outset}"));
            } else if !plain_outset {
                parts.push(format!("{slice} / {width} / {outset}"));
            } else if !plain_width {
                parts.push(format!("{slice} / {width}"));
            } else if slice != initial(1) {
                parts.push(slice.clone());
            }
            if repeat != initial(4) {
                parts.push(repeat.clone());
            }
            if let [mode] = mode
                && mode != initial(5)
            {
                parts.push(mode.clone());
            }
            if parts.is_empty() { initial(0).to_owned() } else { parts.join(" ") }
        }
        (Form::GridTemplate, [rows, columns, areas]) => super::grid::join_grid_template(rows, columns, areas),
        (Form::Grid, texts) => super::grid::join_grid(texts),
        (Form::GridLanes, texts) => super::grid::join_grid_lanes(texts),
        (Form::Container, [name, kind]) => {
            if kind == initial(1) {
                name.clone()
            } else {
                format!("{name} / {kind}")
            }
        }
        (Form::AnyOrderShort, texts) => any_order_text(texts, initial),
        (Form::Offset, [path, distance, rotate, anchor, position]) => {
            let mut parts: Vec<&str> = Vec::new();
            if position != "normal" {
                parts.push(position);
            }
            let turned = match rotate.strip_prefix("auto") {
                Some("") => false,
                Some(angle) => angle.trim().trim_end_matches(|c: char| c.is_ascii_alphabetic()).parse::<f32>() != Ok(0.0),
                None => true,
            };
            let plain = distance == "0px" && !turned;
            if path != "none" || !plain || parts.is_empty() {
                parts.push(path);
            }
            if distance != "0px" {
                parts.push(distance);
            }
            if turned {
                parts.push(rotate);
            }
            let main = parts.join(" ");
            if anchor == "auto" { main } else { format!("{main} / {anchor}") }
        }
        (Form::FontVariant, texts) => {
            let rest_normal = texts.iter().skip(1).all(|t| t == "normal");
            match texts.first().map(String::as_str) {
                Some("none") if rest_normal => "none".to_owned(),
                Some("none") | None => String::new(),
                Some(_) => {
                    let parts: Vec<&str> = texts.iter().map(String::as_str).filter(|t| *t != "normal").collect();
                    if parts.is_empty() { "normal".to_owned() } else { parts.join(" ") }
                }
            }
        }
        (Form::FontSynthesis, [weight, style, small_caps, position]) => join_font_synthesis(weight, style, small_caps, position),
        (Form::LegacyBreak, [value]) => legacy_break_text(id, value).to_owned(),
        (Form::AnimationRange, [start, end]) => super::animation::join_animation_range(start, end),
        (Form::Timeline, texts) => super::animation::join_timeline(texts),
        (Form::SideRadius, texts) => super::decoration::join_side_radius(texts),
        (Form::Corner, texts) => super::decoration::join_corner(id, texts),
        (Form::PositionTry, [order, fallbacks]) => {
            if order == initial(0) {
                fallbacks.clone()
            } else {
                format!("{order} {fallbacks}")
            }
        }
        (Form::LineClamp, [max_lines, ellipsis, rest]) => join_line_clamp(max_lines, ellipsis, rest, false),
        (Form::WebkitLineClamp, [max_lines, ellipsis, rest]) => join_line_clamp(max_lines, ellipsis, rest, true),
        (Form::TextBox, [trim, edge]) => match (trim.as_str(), edge.as_str()) {
            ("none", "auto") => "normal".to_owned(),
            (trim, "auto") => trim.to_owned(),
            ("trim-both", edge) => edge.to_owned(),
            (trim, edge) => format!("{trim} {edge}"),
        },
        (Form::TextSpacing, [trim, autospace]) => match (trim.as_str(), autospace.as_str()) {
            ("space-all", "no-autospace") => "none".to_owned(),
            ("auto", "auto") => "auto".to_owned(),
            ("auto", _) | (_, "auto") => String::new(),
            ("normal", "normal") => "normal".to_owned(),
            ("normal", a) => a.to_owned(),
            (t, "normal") => t.to_owned(),
            (t, a) => format!("{t} {a}"),
        },
        (Form::Font, [style, caps, weight, width, size, line_height, family]) => {
            if !matches!(caps.as_str(), "normal" | "small-caps") || family.is_empty() {
                return String::new();
            }
            let simplest = width.strip_prefix("calc(").and_then(|v| v.strip_suffix(')')).unwrap_or(width);
            let width = match simplest.strip_suffix('%').and_then(|v| v.parse::<f32>().ok()) {
                Some(v) => match crate::values::font::WIDTH_KEYWORDS.iter().find(|(_, p)| *p == v) {
                    Some((k, _)) => (*k).to_owned(),
                    None => return String::new(),
                },
                None if crate::values::font::WIDTH_KEYWORDS.iter().any(|(k, _)| k == width) => width.clone(),
                None => return String::new(),
            };
            let weight = if weight == "400" { "normal" } else { weight.as_str() };
            let mut parts: Vec<String> =
                [style.as_str(), caps.as_str(), weight, width.as_str()].iter().filter(|t| **t != "normal").map(|t| (*t).to_owned()).collect();
            if line_height == "normal" {
                parts.push(size.clone());
            } else {
                parts.push(format!("{size} / {line_height}"));
            }
            parts.push(family.clone());
            parts.join(" ")
        }
        _ => String::new(),
    }
}

fn parse_font_synthesis(input: &mut Parser, longhands: &[LonghandId]) -> PResult<Vec<Declaration>> {
    let [weight, style, small_caps, position] = longhands else { return invalid() };
    if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
        input.expect_exhausted()?;
        return longhands.iter().map(|l| value(*l, "none")).collect();
    }
    let mut seen: [Option<&str>; 4] = [None; 4];
    while !input.is_exhausted() {
        let word = input.expect_ident()?.to_ascii_lowercase();
        let (slot, text) = match word.as_str() {
            "weight" => (0, "auto"),
            "style" => (1, "auto"),
            "oblique-only" => (1, "oblique-only"),
            "small-caps" => (2, "auto"),
            "position" => (3, "auto"),
            _ => return invalid(),
        };
        match seen.get_mut(slot) {
            Some(cell @ None) => *cell = Some(text),
            _ => return invalid(),
        }
    }
    if seen.iter().all(Option::is_none) {
        return invalid();
    }
    let [w, s, c, p] = seen;
    Ok(vec![
        value(*weight, w.unwrap_or("none"))?,
        value(*style, s.unwrap_or("none"))?,
        value(*small_caps, c.unwrap_or("none"))?,
        value(*position, p.unwrap_or("none"))?,
    ])
}

fn join_font_synthesis(weight: &str, style: &str, small_caps: &str, position: &str) -> String {
    let style_word = match style {
        "oblique-only" => Some("oblique-only"),
        "auto" => Some("style"),
        _ => None,
    };
    let words: Vec<&str> =
        [(weight == "auto").then_some("weight"), style_word, (small_caps == "auto").then_some("small-caps"), (position == "auto").then_some("position")]
            .into_iter()
            .flatten()
            .collect();
    if words.is_empty() { "none".to_owned() } else { words.join(" ") }
}

fn parse_timeline(input: &mut Parser, view: bool) -> PResult<Vec<Declaration>> {
    use crate::values::animation::TimelineInset;
    use crate::values::scroll::{TimelineAxes, TimelineAxis, TimelineNames, ViewInsetsOf, timeline_axis, timeline_name, view_inset_pair};
    let (mut names, mut axes, mut insets) = (Vec::new(), Vec::new(), Vec::new());
    loop {
        if names.len() == crate::limits::NAME_LIST {
            return invalid();
        }
        names.push(timeline_name(input)?);
        let (mut axis, mut inset) = (None, None);
        loop {
            if axis.is_none()
                && let Ok(a) = input.try_parse(timeline_axis)
            {
                axis = Some(a);
                continue;
            }
            if view
                && inset.is_none()
                && let Some(pair) = view_inset_pair(input)
            {
                inset = Some(pair);
                continue;
            }
            break;
        }
        axes.push(axis.unwrap_or(TimelineAxis::Block));
        insets.push(inset.unwrap_or([TimelineInset::Auto, TimelineInset::Auto]));
        if input.try_parse(|i| i.expect_comma()).is_err() {
            break;
        }
    }
    input.expect_exhausted()?;
    let (names, axes) = (TimelineNames(names), TimelineAxes(axes));
    Ok(if view {
        vec![Declaration::ViewTimelineName(names), Declaration::ViewTimelineAxis(axes), Declaration::ViewTimelineInset(ViewInsetsOf(insets))]
    } else {
        vec![Declaration::ScrollTimelineName(names), Declaration::ScrollTimelineAxis(axes)]
    })
}

fn parse_animation_range(input: &mut Parser) -> PResult<Vec<Declaration>> {
    use crate::values::animation::{RangeEdgeOf, RangeEnd, RangeStart};
    use crate::values::background::List;
    let (mut starts, mut ends) = (Vec::new(), Vec::new());
    loop {
        if starts.len() == crate::limits::BACKGROUND_LAYERS {
            return invalid();
        }
        let start = <RangeStart as crate::values::Parse>::parse(input)?;
        let end = match input.try_parse(<RangeEnd as crate::values::Parse>::parse) {
            Ok(end) => end,
            Err(_) => match &start {
                RangeEdgeOf::Named(name, _) => RangeEdgeOf::Named(name, None),
                _ => RangeEdgeOf::Normal,
            },
        };
        starts.push(start);
        ends.push(end);
        if input.try_parse(|i| i.expect_comma()).is_err() {
            break;
        }
    }
    input.expect_exhausted()?;
    Ok(vec![Declaration::AnimationRangeStart(List(starts)), Declaration::AnimationRangeEnd(List(ends))])
}

fn legacy_break_words(id: ShorthandId) -> &'static [(&'static str, &'static str)] {
    match (id, id.sets()) {
        (ShorthandId::WebkitTextCombine, _) => &[("none", "none"), ("horizontal", "all")],
        (ShorthandId::WebkitRubyPosition, _) => &[("before", "over"), ("after", "under")],
        (ShorthandId::WebkitColumnBreakBefore | ShorthandId::WebkitColumnBreakAfter, _) => &[("auto", "auto"), ("always", "column"), ("avoid", "avoid")],
        (_, [LonghandId::BreakInside]) => &[("auto", "auto"), ("avoid", "avoid")],
        _ => &[("auto", "auto"), ("always", "page"), ("avoid", "avoid"), ("left", "left"), ("right", "right")],
    }
}

fn parse_legacy_break(input: &mut Parser, id: ShorthandId) -> PResult<Vec<Declaration>> {
    let [long] = id.sets() else { return invalid() };
    let word = input.expect_ident()?.to_ascii_lowercase();
    input.expect_exhausted()?;
    match legacy_break_words(id).iter().find(|(legacy, _)| *legacy == word) {
        Some((_, mapped)) => Ok(vec![value(*long, mapped)?]),
        None => invalid(),
    }
}

fn legacy_break_text(id: ShorthandId, value: &str) -> &'static str {
    legacy_break_words(id).iter().find(|(_, mapped)| *mapped == value).map_or("", |(legacy, _)| legacy)
}

fn line_text(texts: [&str; 3], initials: [&str; 3]) -> String {
    let parts: Vec<&str> = texts.iter().zip(initials).filter(|(t, initial)| *t != initial).map(|(t, _)| *t).collect();
    if parts.is_empty() { initials.first().copied().unwrap_or_default().to_owned() } else { parts.join(" ") }
}

fn parse_text_spacing(input: &mut Parser) -> PResult<Vec<Declaration>> {
    use crate::values::TextAutospace;
    use LonghandId as L;
    if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
        input.expect_exhausted()?;
        return Ok(vec![value(L::TextSpacingTrim, "space-all")?, value(L::TextAutospace, "no-autospace")?]);
    }
    if input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
        input.expect_exhausted()?;
        return Ok(vec![value(L::TextSpacingTrim, "auto")?, value(L::TextAutospace, "auto")?]);
    }
    let trim_word = |i: &mut Parser| -> PResult<Declaration> {
        let ident = i.expect_ident()?.to_ascii_lowercase();
        if ident == "auto" {
            return invalid();
        }
        value(L::TextSpacingTrim, &ident)
    };
    let parts = |input: &mut Parser, autospace_first: bool| -> PResult<(Option<Declaration>, Option<Declaration>)> {
        let (mut trim, mut autospace) = (None, None);
        for _ in 0..2 {
            let take_trim = |i: &mut Parser, trim: &mut Option<Declaration>| trim.is_none() && i.try_parse(trim_word).map(|t| *trim = Some(t)).is_ok();
            let take_autospace = |i: &mut Parser, autospace: &mut Option<Declaration>| {
                autospace.is_none() && i.try_parse(TextAutospace::parse_no_auto).map(|a| *autospace = Some(Declaration::TextAutospace(a))).is_ok()
            };
            let order = if autospace_first { [true, false] } else { [false, true] };
            let took = order.into_iter().any(|auto| if auto { take_autospace(input, &mut autospace) } else { take_trim(input, &mut trim) });
            if !took {
                break;
            }
        }
        input.expect_exhausted()?;
        if trim.is_none() && autospace.is_none() {
            return invalid();
        }
        Ok((trim, autospace))
    };
    let (trim, autospace) = match input.try_parse(|i| parts(i, false)) {
        Ok(found) => found,
        Err(_) => parts(input, true)?,
    };
    Ok(vec![
        match trim {
            Some(t) => t,
            None => value(L::TextSpacingTrim, "normal")?,
        },
        match autospace {
            Some(a) => a,
            None => value(L::TextAutospace, "normal")?,
        },
    ])
}

fn parse_line_clamp(input: &mut Parser, webkit: bool) -> PResult<Vec<Declaration>> {
    use crate::values::misc::{MaxLinesOf, positive_integer};
    use crate::values::{BlockEllipsis, Parse};
    use LonghandId as L;
    if input.try_parse(|i| i.expect_ident_matching("none")).is_ok() {
        input.expect_exhausted()?;
        return Ok(vec![value(L::MaxLines, "auto")?, value(L::BlockEllipsis, "no-ellipsis")?, value(L::Continue, "normal")?]);
    }
    if webkit {
        let count = positive_integer(input)?;
        input.expect_exhausted()?;
        return Ok(vec![
            Declaration::MaxLines(MaxLinesOf { count: Some(count), auto: false }),
            value(L::BlockEllipsis, "ellipsis")?,
            value(L::Continue, "-webkit-legacy")?,
        ]);
    }
    let (mut count, mut auto, mut ellipsis) = (None, false, None);
    for _ in 0..3 {
        if count.is_none()
            && let Ok(n) = input.try_parse(positive_integer)
        {
            count = Some(n);
        } else if !auto && input.try_parse(|i| i.expect_ident_matching("auto")).is_ok() {
            auto = true;
        } else if ellipsis.is_none()
            && let Ok(e) = input.try_parse(BlockEllipsis::parse)
        {
            ellipsis = Some(e);
        } else {
            break;
        }
    }
    if count.is_none() && !auto && ellipsis.is_none() {
        return invalid();
    }
    let legacy = input.try_parse(|i| i.expect_ident_matching("-webkit-legacy")).is_ok();
    input.expect_exhausted()?;
    let auto = auto || count.is_none();
    Ok(vec![
        Declaration::MaxLines(MaxLinesOf { count, auto }),
        Declaration::BlockEllipsis(ellipsis.unwrap_or(BlockEllipsis::Ellipsis)),
        value(L::Continue, if legacy { "-webkit-legacy" } else { "collapse" })?,
    ])
}

fn join_line_clamp(max_lines: &str, ellipsis: &str, rest: &str, webkit: bool) -> String {
    let none = max_lines == "auto" && ellipsis == "no-ellipsis";
    match rest {
        "normal" if none => "none".to_owned(),
        "-webkit-legacy" if webkit => {
            if ellipsis == "ellipsis" && !max_lines.contains("auto") {
                max_lines.to_owned()
            } else {
                String::new()
            }
        }
        "collapse" | "-webkit-legacy" if !webkit => {
            let mut out = max_lines.to_owned();
            if ellipsis != "ellipsis" {
                out.push(' ');
                out.push_str(ellipsis);
            }
            if rest == "-webkit-legacy" {
                out.push_str(" -webkit-legacy");
            }
            out
        }
        _ => String::new(),
    }
}

fn parse_text_box(input: &mut Parser) -> PResult<Vec<Declaration>> {
    use LonghandId as L;
    if input.try_parse(|i| i.expect_ident_matching("normal")).is_ok() {
        input.expect_exhausted()?;
        return Ok(vec![value(L::TextBoxTrim, "none")?, value(L::TextBoxEdge, "auto")?]);
    }
    let (mut trim, mut edge) = (None, None);
    for _ in 0..2 {
        if trim.is_none()
            && let Ok(d) = input.try_parse(|i| parse_longhand_value(L::TextBoxTrim, i))
        {
            trim = Some(d);
            continue;
        }
        if edge.is_none()
            && let Ok(d) = input.try_parse(|i| parse_longhand_value(L::TextBoxEdge, i))
        {
            edge = Some(d);
            continue;
        }
        break;
    }
    input.expect_exhausted()?;
    match (trim, edge) {
        (None, None) => invalid(),
        (trim, edge) => Ok(vec![
            match trim {
                Some(d) => d,
                None => value(L::TextBoxTrim, "trim-both")?,
            },
            match edge {
                Some(d) => d,
                None => value(L::TextBoxEdge, "auto")?,
            },
        ]),
    }
}
