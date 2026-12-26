#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CssomError {
    NotFound,
    Syntax,
    IndexSize,
    HierarchyRequest,
    InvalidState,
    NotSupported,
    Limit,
}

impl CssomError {
    pub fn dom_exception_name(self) -> &'static str {
        match self {
            CssomError::NotFound => "NotFoundError",
            CssomError::Syntax => "SyntaxError",
            CssomError::IndexSize => "IndexSizeError",
            CssomError::HierarchyRequest => "HierarchyRequestError",
            CssomError::InvalidState => "InvalidStateError",
            CssomError::NotSupported => "NotSupportedError",
            CssomError::Limit => "QuotaExceededError",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CssRuleInfo {
    pub interface: &'static str,
    pub rule_type: u16,
    pub css_text: String,
    pub has_child_rules: bool,
    pub has_style: bool,
    pub has_style_sheet: bool,
    pub attributes: Vec<(&'static str, String)>,
}

impl CssRuleInfo {
    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes.iter().find(|(n, _)| *n == name).map(|(_, v)| v.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportRequest {
    pub path: Vec<usize>,
    pub url: String,
}

fn known_property(name: &str) -> bool {
    crate::properties::PropertyId::parse(name).is_some()
}

pub fn property_names() -> &'static [&'static str] {
    &crate::properties::PROPERTY_NAMES
}

pub fn declaration_is_valid(property: &str, value: &str) -> bool {
    known_property(property) && crate::properties::DeclarationBlock::default().set_property(property, value, "")
}

pub fn media_queries(text: &str) -> Vec<String> {
    crate::stylesheets::media::MediaList::parse_text(text).queries()
}

pub fn css_supports_declaration(property: &str, value: &str) -> bool {
    if property.trim_matches(|c: char| matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0c')) != property {
        return false;
    }
    let mut tokens = cssparser::Parser::new(value);
    while let Ok(token) = tokens.next() {
        if matches!(token, cssparser::Token::Delim('!')) {
            return false;
        }
    }
    crate::stylesheets::supports::declaration_supported(property, value, crate::properties::ParseMode::Author)
}

fn style_block(text: &str) -> crate::properties::DeclarationBlock {
    crate::properties::DeclarationBlock::parse(text)
}

pub fn style_attr_serialize(text: &str) -> String {
    style_block(text).css_text()
}

pub fn style_attr_property_names(text: &str) -> Vec<String> {
    let block = style_block(text);
    (0..block.len()).filter_map(|i| block.item(i)).collect()
}

pub fn style_attr_get_property(text: &str, property: &str) -> String {
    style_block(text).property_value(property)
}

pub fn style_attr_property_priority(text: &str, property: &str) -> bool {
    style_block(text).property_priority(property) == "important"
}

pub fn style_attr_set_property(text: &str, property: &str, value: &str, important: bool) -> Option<String> {
    if !known_property(property) {
        return None;
    }
    let mut block = style_block(text);
    if value.is_empty() {
        block.remove_property(property);
        return Some(block.css_text());
    }
    if !declaration_is_valid(property, value) {
        return None;
    }
    block.set_property(property, value, if important { "important" } else { "" });
    Some(block.css_text())
}

pub fn style_attr_remove_property(text: &str, property: &str) -> Option<(String, String)> {
    if !known_property(property) {
        return None;
    }
    let mut block = style_block(text);
    let old = block.remove_property(property);
    Some((block.css_text(), old))
}

pub fn parse_color(text: &str) -> Option<[f64; 4]> {
    use crate::values::{AbsoluteColor, Color, Parse, ToComputed};
    let mut parser = cssparser::Parser::new(text);
    parser.set_nested_block_limit(crate::limits::PARSE_NESTING);
    let color = parser.parse_entirely(Color::parse).ok()?;
    let device = crate::values::Device::default();
    let cx = crate::stylesheets::media::media_context(&device);
    let absolute = color.to_computed(&cx).resolve(&AbsoluteColor::BLACK);
    let channel = |v: f32| if v.is_finite() { f64::from(v).clamp(0.0, 1.0) } else { 0.0 };
    let [r, g, b, a] = absolute.to_srgb();
    Some([channel(r), channel(g), channel(b), channel(a)])
}
