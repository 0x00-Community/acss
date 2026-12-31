use cssparser::Parser;

use super::{Context, PResult, Parse, ToComputed, ToCss, invalid, resolved_as_computed};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Outside {
    Block,
    Inline,
    RunIn,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Inside {
    Flow,
    FlowRoot,
    Table,
    Flex,
    Grid,
    GridLanes,
    Ruby,
    Math,
    WebkitBox,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Internal {
    TableRowGroup,
    TableHeaderGroup,
    TableFooterGroup,
    TableRow,
    TableCell,
    TableColumnGroup,
    TableColumn,
    TableCaption,
    RubyBase,
    RubyText,
    RubyBaseContainer,
    RubyTextContainer,
}

impl Internal {
    pub fn is_ruby(self) -> bool {
        matches!(self, Internal::RubyBase | Internal::RubyText | Internal::RubyBaseContainer | Internal::RubyTextContainer)
    }
}

const INTERNAL: [(Internal, &str); 12] = [
    (Internal::TableRowGroup, "table-row-group"),
    (Internal::TableHeaderGroup, "table-header-group"),
    (Internal::TableFooterGroup, "table-footer-group"),
    (Internal::TableRow, "table-row"),
    (Internal::TableCell, "table-cell"),
    (Internal::TableColumnGroup, "table-column-group"),
    (Internal::TableColumn, "table-column"),
    (Internal::TableCaption, "table-caption"),
    (Internal::RubyBase, "ruby-base"),
    (Internal::RubyText, "ruby-text"),
    (Internal::RubyBaseContainer, "ruby-base-container"),
    (Internal::RubyTextContainer, "ruby-text-container"),
];

const INSIDE: [(Inside, &str); 8] = [
    (Inside::Flow, "flow"),
    (Inside::FlowRoot, "flow-root"),
    (Inside::Table, "table"),
    (Inside::Flex, "flex"),
    (Inside::Grid, "grid"),
    (Inside::GridLanes, "grid-lanes"),
    (Inside::Ruby, "ruby"),
    (Inside::Math, "math"),
];

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Display {
    Pair { outside: Outside, inside: Inside, list_item: bool },
    Internal(Internal),
    Contents,
    None,
}

impl Display {
    pub const INLINE: Display = Display::Pair { outside: Outside::Inline, inside: Inside::Flow, list_item: false };
    pub const INLINE_BLOCK: Display = Display::Pair { outside: Outside::Inline, inside: Inside::FlowRoot, list_item: false };
    pub const BLOCK: Display = Display::Pair { outside: Outside::Block, inside: Inside::Flow, list_item: false };

    pub fn is_none(self) -> bool {
        self == Display::None
    }

    pub fn is_list_item(self) -> bool {
        matches!(self, Display::Pair { list_item: true, .. })
    }

    pub fn blockified(self, root: bool) -> Display {
        match self {
            Display::Pair { outside: Outside::Inline, inside: Inside::FlowRoot, list_item: false } => Display::BLOCK,
            Display::Pair { inside, list_item, .. } => Display::Pair { outside: Outside::Block, inside, list_item },
            Display::Internal(_) => Display::BLOCK,
            Display::Contents if root => Display::BLOCK,
            other => other,
        }
    }

    pub fn inlinized(self) -> Display {
        match self {
            Display::Pair { outside: Outside::Block, inside: Inside::Flow, list_item: false } => Display::INLINE_BLOCK,
            Display::Pair { outside: Outside::Block, inside, list_item } => Display::Pair { outside: Outside::Inline, inside, list_item },
            other => other,
        }
    }

    pub fn has_containment(self) -> bool {
        match self {
            Display::Pair { .. } | Display::Internal(Internal::TableCell | Internal::TableCaption) => true,
            Display::Internal(_) | Display::Contents | Display::None => false,
        }
    }

    pub fn can_scroll(self) -> bool {
        match self {
            Display::Pair { outside: Outside::Inline, inside: Inside::Flow | Inside::Ruby, .. } | Display::Pair { inside: Inside::Table, .. } => false,
            other => other.has_containment(),
        }
    }

    pub fn holds_ruby(self) -> bool {
        matches!(self, Display::Pair { inside: Inside::Ruby, .. } | Display::Internal(Internal::RubyText))
    }

    pub fn goes_on_with_ruby(self, around: bool) -> bool {
        let inline = match self {
            Display::Pair { outside: Outside::Inline, inside: Inside::Flow, .. } => true,
            Display::Internal(internal) => internal.is_ruby(),
            _ => false,
        };
        self.holds_ruby() || (around && inline)
    }

    pub fn is_block_container(self) -> bool {
        match self {
            Display::Pair { outside, inside, .. } => inside == Inside::FlowRoot || (inside == Inside::Flow && outside == Outside::Block),
            Display::Internal(internal) => matches!(internal, Internal::TableCell | Internal::TableCaption),
            Display::Contents | Display::None => false,
        }
    }

    pub fn is_block_level(self) -> bool {
        matches!(self, Display::Pair { outside: Outside::Block, .. })
    }
}

impl Parse for Display {
    fn parse(input: &mut Parser) -> PResult<Self> {
        let first = input.expect_ident()?.to_ascii_lowercase();
        let single = match first.as_str() {
            "none" => Some(Display::None),
            "contents" => Some(Display::Contents),
            "inline-block" => Some(Display::Pair { outside: Outside::Inline, inside: Inside::FlowRoot, list_item: false }),
            "inline-table" => Some(Display::Pair { outside: Outside::Inline, inside: Inside::Table, list_item: false }),
            "inline-flex" => Some(Display::Pair { outside: Outside::Inline, inside: Inside::Flex, list_item: false }),
            "-webkit-flex" => Some(Display::Pair { outside: Outside::Block, inside: Inside::Flex, list_item: false }),
            "-webkit-inline-flex" => Some(Display::Pair { outside: Outside::Inline, inside: Inside::Flex, list_item: false }),
            "inline-grid" => Some(Display::Pair { outside: Outside::Inline, inside: Inside::Grid, list_item: false }),
            "inline-grid-lanes" => Some(Display::Pair { outside: Outside::Inline, inside: Inside::GridLanes, list_item: false }),
            "-webkit-box" => Some(Display::Pair { outside: Outside::Block, inside: Inside::WebkitBox, list_item: false }),
            "-webkit-inline-box" => Some(Display::Pair { outside: Outside::Inline, inside: Inside::WebkitBox, list_item: false }),
            other => INTERNAL.iter().find(|(_, n)| *n == other).map(|(i, _)| Display::Internal(*i)),
        };
        if let Some(d) = single {
            return Ok(d);
        }
        let mut outside = None;
        let mut inside = None;
        let mut list_item = false;
        let mut word = Some(first);
        while let Some(w) = word.take() {
            match w.as_str() {
                "block" if outside.is_none() => outside = Some(Outside::Block),
                "inline" if outside.is_none() => outside = Some(Outside::Inline),
                "run-in" if outside.is_none() => outside = Some(Outside::RunIn),
                "list-item" if !list_item => list_item = true,
                other => match INSIDE.iter().find(|(_, n)| *n == other) {
                    Some((i, _)) if inside.is_none() => inside = Some(*i),
                    _ => return invalid(),
                },
            }
            if let Ok(next) = input.try_parse(|i| i.expect_ident().map(|s| s.to_ascii_lowercase())) {
                word = Some(next);
            }
        }
        if list_item && !matches!(inside, None | Some(Inside::Flow | Inside::FlowRoot)) {
            return invalid();
        }
        let inside = inside.unwrap_or(Inside::Flow);
        let outside = outside.unwrap_or(match inside {
            Inside::Ruby | Inside::Math => Outside::Inline,
            _ => Outside::Block,
        });
        Ok(Display::Pair { outside, inside, list_item })
    }
}

fn inside_name(inside: Inside) -> &'static str {
    INSIDE.iter().find(|(i, _)| *i == inside).map_or("flow", |(_, n)| n)
}

impl ToCss for Display {
    fn to_css(&self, dest: &mut String) {
        match *self {
            Display::None => dest.push_str("none"),
            Display::Contents => dest.push_str("contents"),
            Display::Internal(i) => dest.push_str(INTERNAL.iter().find(|(x, _)| *x == i).map_or("", |(_, n)| n)),
            Display::Pair { outside, inside, list_item: true } => {
                let mut parts = Vec::new();
                match outside {
                    Outside::Block => {}
                    Outside::Inline => parts.push("inline"),
                    Outside::RunIn => parts.push("run-in"),
                }
                if inside != Inside::Flow {
                    parts.push(inside_name(inside));
                }
                parts.push("list-item");
                dest.push_str(&parts.join(" "));
            }
            Display::Pair { outside, inside, list_item: false } => {
                let text = match (outside, inside) {
                    (Outside::Block, Inside::Flow) => "block",
                    (Outside::Inline, Inside::Flow) => "inline",
                    (Outside::RunIn, Inside::Flow) => "run-in",
                    (Outside::Block, Inside::FlowRoot) => "flow-root",
                    (Outside::Inline, Inside::FlowRoot) => "inline-block",
                    (Outside::Block, Inside::Table) => "table",
                    (Outside::Inline, Inside::Table) => "inline-table",
                    (Outside::Block, Inside::Flex) => "flex",
                    (Outside::Inline, Inside::Flex) => "inline-flex",
                    (Outside::Block, Inside::Grid) => "grid",
                    (Outside::Inline, Inside::Grid) => "inline-grid",
                    (Outside::Block, Inside::GridLanes) => "grid-lanes",
                    (Outside::Inline, Inside::GridLanes) => "inline-grid-lanes",
                    (Outside::Inline, Inside::Ruby) => "ruby",
                    (Outside::Block, Inside::Ruby) => "block ruby",
                    (Outside::Inline, Inside::Math) => "math",
                    (Outside::Block, Inside::Math) => "block math",
                    (Outside::Block, Inside::WebkitBox) => "-webkit-box",
                    (Outside::Inline, Inside::WebkitBox) => "-webkit-inline-box",
                    (Outside::RunIn, other) => {
                        dest.push_str("run-in ");
                        dest.push_str(inside_name(other));
                        return;
                    }
                };
                dest.push_str(text);
            }
        }
    }
}

impl ToComputed for Display {
    type Computed = Display;
    fn to_computed(&self, _cx: &Context) -> Display {
        *self
    }
}

resolved_as_computed!(Display);
