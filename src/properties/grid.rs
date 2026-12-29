use cssparser::{Parser, Token};

use super::shorthand::value;
use super::{Declaration, LonghandId, parse_longhand_value};
use crate::values::grid::{BreadthOf, GridLanesDirection, GridTemplate, GridTemplateOf, TrackItem, TrackSize, TrackSizeOf, area_row, line_names};
use crate::values::number::IntegerOrCalc;
use crate::values::{PResult, Parse, ToCss, invalid, write_string};

fn template(input: &mut Parser, rows: LonghandId, columns: LonghandId, areas: LonghandId) -> PResult<Vec<Declaration>> {
    let none = input.try_parse(|i| {
        i.expect_ident_matching("none")?;
        i.expect_exhausted()
    });
    if none.is_ok() {
        return Ok(vec![value(rows, "none")?, value(columns, "none")?, value(areas, "none")?]);
    }
    let plain = input.try_parse(|i| {
        let r = parse_longhand_value(rows, i)?;
        i.expect_delim('/')?;
        let c = parse_longhand_value(columns, i)?;
        i.expect_exhausted()?;
        Ok::<_, cssparser::ParseError<()>>((r, c))
    });
    if let Ok((r, c)) = plain {
        return Ok(vec![r, c, value(areas, "none")?]);
    }
    let mut items: Vec<TrackItem<TrackSize, IntegerOrCalc>> = Vec::new();
    let mut strings = String::new();
    let mut names = input.try_parse(line_names).unwrap_or_default();
    let mut expects_row = !names.is_empty();
    let mut count = 0usize;
    while let Ok(text) = input.try_parse(|i| i.expect_string().map(|s| s.as_ref().to_owned())) {
        count = count.saturating_add(1);
        if count > crate::limits::GRID_TRACKS {
            return invalid();
        }
        if !names.is_empty() {
            items.push(TrackItem::Names(std::mem::take(&mut names)));
        }
        if !strings.is_empty() {
            strings.push(' ');
        }
        write_string(&mut strings, &text);
        let size = input.try_parse(TrackSize::parse).unwrap_or(TrackSizeOf::Breadth(BreadthOf::Auto));
        items.push(TrackItem::Size(size));
        names = input.try_parse(line_names).unwrap_or_default();
        expects_row = false;
        if let Ok(more) = input.try_parse(line_names) {
            names.extend(more);
            expects_row = true;
        }
    }
    if count == 0 || expects_row {
        return invalid();
    }
    if !names.is_empty() {
        items.push(TrackItem::Names(names));
    }
    let column_tracks = if input.try_parse(|i| i.expect_delim('/')).is_ok() {
        match GridTemplate::parse(input)? {
            GridTemplateOf::Tracks(tracks) if !tracks.iter().any(|t| matches!(t, TrackItem::Repeat(..))) => {
                Declaration::GridTemplateColumns(GridTemplateOf::Tracks(tracks))
            }
            _ => return invalid(),
        }
    } else {
        value(columns, "none")?
    };
    input.expect_exhausted()?;
    let Some(row_tracks) = Declaration::GridTemplateRows(GridTemplateOf::Tracks(items)).retarget(rows) else { return invalid() };
    let Some(column_tracks) = column_tracks.retarget(columns) else { return invalid() };
    Ok(vec![row_tracks, column_tracks, value(areas, &strings)?])
}

pub fn parse_grid_template(input: &mut Parser, longhands: &[LonghandId]) -> PResult<Vec<Declaration>> {
    let [rows, columns, areas] = longhands else { return invalid() };
    template(input, *rows, *columns, *areas)
}

fn auto_flow(input: &mut Parser) -> PResult<bool> {
    let mut flow = false;
    let mut dense = false;
    for _ in 0..2 {
        if !flow && input.try_parse(|i| i.expect_ident_matching("auto-flow")).is_ok() {
            flow = true;
        } else if !dense && input.try_parse(|i| i.expect_ident_matching("dense")).is_ok() {
            dense = true;
        }
    }
    if flow { Ok(dense) } else { invalid() }
}

pub fn parse_grid(input: &mut Parser, longhands: &[LonghandId]) -> PResult<Vec<Declaration>> {
    let [rows, columns, areas, auto_rows, auto_columns, flow] = longhands else { return invalid() };
    if let Ok(mut out) = input.try_parse(|i| template(i, *rows, *columns, *areas)) {
        out.push(value(*auto_rows, "auto")?);
        out.push(value(*auto_columns, "auto")?);
        out.push(value(*flow, "row")?);
        return Ok(out);
    }
    if let Ok(dense) = input.try_parse(auto_flow) {
        let sizes = match input.try_parse(|i| parse_longhand_value(*auto_rows, i)) {
            Ok(d) => d,
            Err(_) => value(*auto_rows, "auto")?,
        };
        input.expect_delim('/')?;
        let tracks = parse_longhand_value(*columns, input)?;
        input.expect_exhausted()?;
        return Ok(vec![
            value(*rows, "none")?,
            tracks,
            value(*areas, "none")?,
            sizes,
            value(*auto_columns, "auto")?,
            value(*flow, if dense { "row dense" } else { "row" })?,
        ]);
    }
    let tracks = parse_longhand_value(*rows, input)?;
    input.expect_delim('/')?;
    let dense = auto_flow(input)?;
    let sizes = match input.try_parse(|i| parse_longhand_value(*auto_columns, i)) {
        Ok(d) => d,
        Err(_) => value(*auto_columns, "auto")?,
    };
    input.expect_exhausted()?;
    Ok(vec![
        tracks,
        value(*columns, "none")?,
        value(*areas, "none")?,
        value(*auto_rows, "auto")?,
        sizes,
        value(*flow, if dense { "column dense" } else { "column" })?,
    ])
}

pub fn parse_grid_lanes(input: &mut Parser, longhands: &[LonghandId]) -> PResult<Vec<Declaration>> {
    let [areas, columns, rows, direction] = longhands else { return invalid() };
    let (mut cells, mut tracks, mut along) = (None, None, None);
    while !input.is_exhausted() {
        if cells.is_none()
            && let Ok(text) = input.try_parse(|i| i.expect_string().map(|s| s.as_ref().to_owned()))
        {
            cells = Some(text);
        } else if along.is_none()
            && let Ok(d) = input.try_parse(GridLanesDirection::parse)
        {
            along = Some(d);
        } else if tracks.is_none() {
            tracks = Some(GridTemplate::parse(input)?);
        } else {
            return invalid();
        }
    }
    if cells.is_none() && tracks.is_none() && along.is_none() {
        return invalid();
    }
    let along = along.unwrap_or(GridLanesDirection::Along { column: true, track_reverse: false, fill_reverse: false, track_first: false });
    let in_rows = matches!(along, GridLanesDirection::Along { column: false, .. });
    let cells = match cells {
        None => value(*areas, "none")?,
        Some(text) if !in_rows => {
            let mut quoted = String::new();
            write_string(&mut quoted, &text);
            value(*areas, &quoted)?
        }
        Some(text) => {
            let Some(row) = area_row(&text) else { return invalid() };
            let mut quoted = String::new();
            for cell in row {
                write_string(&mut quoted, cell.as_deref().unwrap_or("."));
                quoted.push(' ');
            }
            value(*areas, &quoted)?
        }
    };
    let used = if in_rows { *rows } else { *columns };
    let tracks = match tracks {
        None => value(used, "none")?,
        Some(tracks) => match Declaration::GridTemplateColumns(tracks).retarget(used) {
            Some(tracks) => tracks,
            None => return invalid(),
        },
    };
    let (column_tracks, row_tracks) = if in_rows { (value(*columns, "none")?, tracks) } else { (tracks, value(*rows, "none")?) };
    Ok(vec![cells, column_tracks, row_tracks, value(*direction, &along.css())?])
}

pub fn join_grid_lanes(texts: &[String]) -> String {
    let [areas, columns, rows, direction] = texts else { return String::new() };
    let in_rows = direction.starts_with("row");
    let mut parts = Vec::new();
    if areas != "none" {
        let Some(strings) = area_strings(areas) else { return String::new() };
        if in_rows {
            let names: Vec<&str> = strings.iter().map(|s| s.trim_matches('"')).collect();
            if names.iter().any(|n| n.contains(' ')) {
                return String::new();
            }
            parts.push(format!("\"{}\"", names.join(" ")));
        } else if strings.len() == 1 {
            parts.push(areas.clone());
        } else {
            return String::new();
        }
    }
    let tracks = if in_rows { rows } else { columns };
    if tracks != "none" {
        parts.push(tracks.clone());
    }
    parts.push(direction.clone());
    parts.join(" ")
}

enum Piece {
    Names(String),
    Size(String),
}

fn pieces(text: &str) -> Option<Vec<Piece>> {
    let mut parser = Parser::new(text);
    let mut out = Vec::new();
    loop {
        let start = parser.position();
        let token = match parser.next() {
            Ok(t) => t.clone(),
            Err(_) => return Some(out),
        };
        match token {
            Token::SquareBracketBlock => {
                parser
                    .parse_nested_block(|i| {
                        while i.next().is_ok() {}
                        Ok::<_, cssparser::ParseError<()>>(())
                    })
                    .ok()?;
                out.push(Piece::Names(parser.slice_from(start).trim().to_owned()));
            }
            Token::Function(name) => {
                if name.eq_ignore_ascii_case("repeat") {
                    return None;
                }
                parser
                    .parse_nested_block(|i| {
                        while i.next().is_ok() {}
                        Ok::<_, cssparser::ParseError<()>>(())
                    })
                    .ok()?;
                out.push(Piece::Size(parser.slice_from(start).trim().to_owned()));
            }
            Token::Ident(ident) if ["none", "subgrid", "masonry"].iter().any(|k| ident.eq_ignore_ascii_case(k)) => return None,
            _ => out.push(Piece::Size(parser.slice_from(start).trim().to_owned())),
        }
    }
}

fn area_strings(text: &str) -> Option<Vec<String>> {
    let mut parser = Parser::new(text);
    let mut out = Vec::new();
    while let Ok(token) = parser.next() {
        match token {
            Token::QuotedString(s) => {
                let mut quoted = String::new();
                write_string(&mut quoted, s);
                out.push(quoted);
            }
            _ => return None,
        }
    }
    Some(out)
}

pub fn join_grid_template(rows: &str, columns: &str, areas: &str) -> String {
    if areas == "none" {
        return if rows == "none" && columns == "none" { "none".to_owned() } else { format!("{rows} / {columns}") };
    }
    let (Some(row_pieces), Some(strings)) = (pieces(rows), area_strings(areas)) else { return String::new() };
    if columns != "none" && pieces(columns).is_none() {
        return String::new();
    }
    if row_pieces.iter().filter(|p| matches!(p, Piece::Size(_))).count() != strings.len() {
        return String::new();
    }
    let mut parts: Vec<String> = Vec::new();
    let mut strings = strings.into_iter();
    for piece in row_pieces {
        match piece {
            Piece::Names(names) => parts.push(names),
            Piece::Size(size) => {
                parts.extend(strings.next());
                if size != "auto" {
                    parts.push(size);
                }
            }
        }
    }
    let mut out = parts.join(" ");
    if columns != "none" {
        out.push_str(" / ");
        out.push_str(columns);
    }
    out
}

pub fn join_grid(texts: &[String]) -> String {
    let [rows, columns, areas, auto_rows, auto_columns, flow] = texts else { return String::new() };
    let dense = flow.ends_with("dense");
    let column = flow.starts_with("column");
    let lead = if dense { "auto-flow dense" } else { "auto-flow" };
    if auto_rows == "auto" && auto_columns == "auto" && flow == "row" {
        return join_grid_template(rows, columns, areas);
    }
    if areas != "none" {
        return String::new();
    }
    if column && auto_rows == "auto" && columns == "none" {
        return if auto_columns == "auto" { format!("{rows} / {lead}") } else { format!("{rows} / {lead} {auto_columns}") };
    }
    if !column && auto_columns == "auto" && rows == "none" {
        return if auto_rows == "auto" { format!("{lead} / {columns}") } else { format!("{lead} {auto_rows} / {columns}") };
    }
    String::new()
}
